//! The worm-like carvers (WG-CAVES2): **tube networks** (a graph of tunnels between jittered lattice nodes, with rooms at some of them) and
//! **rifts** (a winding path of slots: wide and shallow, deep and narrow, or branching).
//!
//! Tubes are a function of the position (every lattice node and edge is a hash of its place, so a chunk finds all the edges that touch it and
//! two chunks agree); rifts have starts like the vanilla ravines: a start chunk draws its rifts from a `Random` seeded by (seed, carver, start
//! chunk) and every chunk within the rift's reach carves the part of the path inside it.

use super::noise;
use super::{hash, mix64, unit, Rule, Sink};
use crate::gen_config::{ExtraCarver, RiftShape};
use crate::math_helper::{cos, floor_d, sin};
use mc_jvm::JavaRandom;

const SALT_TUBE: u64 = 0x7137_4491_b5c0_fbcf;
const SALT_RIFT: u64 = 0xe9b5_dba5_3956_c25b;
const TAU: f64 = std::f64::consts::TAU;
const PI: f64 = std::f64::consts::PI;

/// The rows a rule's carver may change.
#[inline]
fn rows(sink: &Sink, rule: &Rule) -> (i32, i32) {
    match rule.clip {
        Some((a, b)) => (a.max(1), b.min(sink.col_h - 2)),
        None => (1, sink.col_h - 2),
    }
}

/// Carves an ellipsoid of cells (semi-axes `r`) round `c`, clipped to the chunk and the carver's rows.
fn ball(sink: &mut Sink, rule: &Rule, c: [f64; 3], r: [f64; 3]) {
    let (lo, hi) = rows(sink, rule);
    let x0 = (floor_d(c[0] - r[0]).wrapping_sub(sink.base_x)).max(0);
    let x1 = (floor_d(c[0] + r[0]).wrapping_sub(sink.base_x)).min(15);
    let z0 = (floor_d(c[2] - r[2]).wrapping_sub(sink.base_z)).max(0);
    let z1 = (floor_d(c[2] + r[2]).wrapping_sub(sink.base_z)).min(15);
    let y0 = floor_d(c[1] - r[1]).max(lo);
    let y1 = floor_d(c[1] + r[1]).min(hi);
    if x0 > x1 || z0 > z1 || y0 > y1 {
        return;
    }
    for x in x0..=x1 {
        let dx = (x.wrapping_add(sink.base_x) as f64 + 0.5 - c[0]) / r[0];
        if dx * dx >= 1.0 {
            continue;
        }
        for z in z0..=z1 {
            let dz = (z.wrapping_add(sink.base_z) as f64 + 0.5 - c[2]) / r[2];
            let dxz = dx * dx + dz * dz;
            if dxz >= 1.0 {
                continue;
            }
            for row in y0..=y1 {
                let dy = (row as f64 + 0.5 - c[1]) / r[1];
                if dxz + dy * dy < 1.0 {
                    sink.carve(rule, x, z, row);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// tube networks

/// A node of the lattice: its hash and its position.
fn node(seed: u64, idx: usize, (i, j, k): (i32, i32, i32), s: f64, lo: f64, sy: f64) -> (u64, [f64; 3]) {
    let h = hash(seed, SALT_TUBE, idx as i32, i.wrapping_mul(31).wrapping_add(j), k);
    let p = [(i as f64 + 0.1 + 0.8 * unit(mix64(h ^ 1))) * s, lo + (j as f64 + 0.1 + 0.8 * unit(mix64(h ^ 2))) * sy, (k as f64 + 0.1 + 0.8 * unit(mix64(h ^ 3))) * s];
    (h, p)
}

/// A tube network: nodes on a jittered lattice, each joined to its +x, +z and +y neighbours with some chance, a room at some nodes.
pub(super) fn tubes(seed: u64, idx: usize, e: &ExtraCarver, sink: &mut Sink) {
    let rule = Rule::of(e, idx);
    let (lo, hi) = rows(sink, &rule);
    let (lo, hi) = (lo.max(e.min_y), hi.min(e.max_y));
    if lo > hi {
        return;
    }
    let s = (40.0 / e.frequency.max(0.25)).clamp(14.0, 160.0);
    let span = (hi - lo + 1) as f64;
    let ny = ((span / (s * 0.7)).ceil() as i32).clamp(1, 12);
    let sy = span / ny as f64;
    let r = e.size;
    let margin = 0.5 * s + 4.0 * r + 6.0;
    let (x0, z0) = (sink.base_x as f64, sink.base_z as f64);
    let (i0, i1) = (floor_d((x0 - margin) / s) - 2, floor_d((x0 + 16.0 + margin) / s) + 1);
    let (k0, k1) = (floor_d((z0 - margin) / s) - 2, floor_d((z0 + 16.0 + margin) / s) + 1);
    let n = |i, j, k| node(seed, idx, (i, j, k), s, lo as f64, sy);
    for i in i0..=i1 {
        for k in k0..=k1 {
            for j in 0..ny {
                let (h, a) = n(i, j, k);
                if unit(mix64(h ^ 0x51)) < 0.3 {
                    let rr = r * (1.6 + unit(mix64(h ^ 0x52)));
                    ball(sink, &rule, a, [rr, rr * 0.7, rr]);
                }
                for dir in 0..3u64 {
                    let (ni, nj, nk) = match dir {
                        0 => (i + 1, j, k),
                        1 => (i, j, k + 1),
                        _ => (i, j + 1, k),
                    };
                    if nj >= ny {
                        continue;
                    }
                    let chance = [0.8, 0.8, 0.5][dir as usize];
                    if unit(mix64(h ^ (0xE0 + dir))) >= chance {
                        continue;
                    }
                    let (_, b) = n(ni, nj, nk);
                    edge(sink, &rule, mix64(h ^ (dir << 8) ^ 0x77), a, b, r);
                }
            }
        }
    }
}

/// One tube from `a` to `b`: a line pushed sideways by smooth noise (zero at both ends), carved as a chain of balls.
fn edge(sink: &mut Sink, rule: &Rule, h: u64, a: [f64; 3], b: [f64; 3], r: f64) {
    let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if len < 1.0 {
        return;
    }
    let amp = (0.16 * len).min(9.0);
    // the chunk against the segment's box
    let pad = amp + 1.4 * r + 2.0;
    let (bx, bz) = (sink.base_x as f64, sink.base_z as f64);
    if a[0].max(b[0]) + pad < bx || a[0].min(b[0]) - pad > bx + 16.0 || a[2].max(b[2]) + pad < bz || a[2].min(b[2]) - pad > bz + 16.0 {
        return;
    }
    let steps = len.ceil() as i32;
    for t in 0..=steps {
        let u = t as f64 / steps as f64;
        let env = sin((u * PI) as f32) as f64;
        let along = u * len;
        let w = |axis: u64| (noise::value(h ^ axis, along / 14.0, axis as f64 * 7.3, 0.5) as f64 - 0.5) * 2.0 * amp * env;
        let p = [a[0] + d[0] * u + w(1), a[1] + d[1] * u + w(2), a[2] + d[2] * u + w(3)];
        let rad = r * (0.85 + 0.3 * noise::value(h ^ 9, along / 9.0, 3.1, 0.5) as f64);
        ball(sink, rule, p, [rad, rad * 0.9, rad]);
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// rifts

/// One point of a rift's path: x, z, the half width there and the heading of the path.
type Pt = (f64, f64, f64, f64);

/// A winding path of `len` blocks from (x, z), a point every 2 blocks, with the half width swelling in the middle and tapering at the ends.
fn walk(r: &JavaRandom, shape: u64, salt: f64, (mut x, mut z): (f64, f64), heading: f64, len: f64, w: f64) -> Vec<Pt> {
    let steps = ((len / 2.0) as i32).max(2);
    let (mut th, mut dth) = (heading, 0.0f64);
    let mut out = Vec::with_capacity(steps as usize);
    for i in 0..steps {
        dth = dth * 0.8 + (r.next_double() - 0.5) * 0.30;
        th += dth;
        x += cos(th as f32) as f64 * 2.0;
        z += sin(th as f32) as f64 * 2.0;
        let t = (i as f64 + 0.5) / steps as f64;
        let prof = (sin((t * PI) as f32) as f64).max(0.0).sqrt();
        let wob = 0.8 + 0.4 * noise::value(shape, i as f64 * 0.2, salt, 0.5) as f64;
        out.push((x, z, w * prof * wob, th));
    }
    out
}

/// Rifts started in chunk `start`, clipped to the sink's chunk.
pub(super) fn rifts(seed: u64, idx: usize, e: &ExtraCarver, start: (i32, i32), sink: &mut Sink) {
    let r = JavaRandom::new(hash(seed, SALT_RIFT, idx as i32, start.0, start.1) as i64);
    let rule = Rule::of(e, idx);
    let (lo, hi) = rows(sink, &rule);
    let (lo, hi) = (lo.max(e.min_y), hi.min(e.max_y));
    for _ in 0..crate::gen_draw::count(&r, e.frequency) {
        let x = start.0.wrapping_mul(16).wrapping_add(r.next_int_bounded(16)) as f64 + 0.5;
        let z = start.1.wrapping_mul(16).wrapping_add(r.next_int_bounded(16)) as f64 + 0.5;
        let heading = r.next_double() * TAU;
        let len = 70.0 + r.next_double() * 50.0;
        let w = e.rift_half_width() * (0.8 + 0.4 * r.next_double());
        let roll = r.next_double();
        let shape = hash(r.next_long() as u64, SALT_RIFT, idx as i32, 1, 0);
        // the centre row of the rift and its half height (a wide one is a shallow trough somewhere in the range; the others use the whole range)
        let (centre, half) = match e.variant {
            RiftShape::Wide => {
                let hh = (1.5 + e.size * 0.8).min(10.0);
                let span = (e.max_y - e.min_y) as f64;
                (e.min_y as f64 + hh + roll * (span - 2.0 * hh).max(0.0), hh)
            }
            _ => ((e.min_y + e.max_y) as f64 * 0.5 + 0.5, (e.max_y - e.min_y + 1) as f64 * 0.5),
        };
        let main = walk(&r, shape, 0.0, (x, z), heading, len, w);
        let mut parts: Vec<(Vec<Pt>, f64)> = vec![(main.clone(), half)];
        if e.variant == RiftShape::Branching {
            // 2 or 3 side branches from the middle of the path, narrower and not as deep
            for b in 0..2 + r.next_int_bounded(2) {
                let at = main.len() / 5 + r.next_int_bounded((main.len() as i32 * 3 / 5).max(1)) as usize;
                let (px, pz, pw, base) = main[at.min(main.len() - 1)];
                let side = if r.next_boolean() { 1.0 } else { -1.0 };
                let h2 = base + side * (0.6 + 0.6 * r.next_double());
                let blen = 25.0 + r.next_double() * 25.0;
                parts.push((walk(&r, shape, 5.0 + b as f64, (px, pz), h2, blen, (pw * 0.7).max(1.0)), half * 0.6));
            }
        }
        for (pts, hh) in parts {
            for &(px, pz, pw, _) in &pts {
                rift_point(sink, &rule, e.variant, (px, pz, pw), centre, hh, (lo, hi));
            }
        }
    }
}

/// Carves the slice of a rift at one path point.
fn rift_point(sink: &mut Sink, rule: &Rule, shape: RiftShape, (px, pz, pw): (f64, f64, f64), centre: f64, half: f64, (lo, hi): (i32, i32)) {
    if pw < 0.4 {
        return;
    }
    let x0 = (floor_d(px - pw).wrapping_sub(sink.base_x)).max(0);
    let x1 = (floor_d(px + pw).wrapping_sub(sink.base_x)).min(15);
    let z0 = (floor_d(pz - pw).wrapping_sub(sink.base_z)).max(0);
    let z1 = (floor_d(pz + pw).wrapping_sub(sink.base_z)).min(15);
    if x0 > x1 || z0 > z1 {
        return;
    }
    let (y0, y1) = match shape {
        RiftShape::Wide => (floor_d(centre - half * 1.2).max(lo), floor_d(centre + half).min(hi)),
        _ => (lo, hi),
    };
    for x in x0..=x1 {
        let dx = x.wrapping_add(sink.base_x) as f64 + 0.5 - px;
        for z in z0..=z1 {
            let dz = z.wrapping_add(sink.base_z) as f64 + 0.5 - pz;
            let d2 = (dx * dx + dz * dz) / (pw * pw);
            if d2 >= 1.0 {
                continue;
            }
            for row in y0..=y1 {
                let mut u = (row as f64 + 0.5 - centre) / half;
                let inside = match shape {
                    // a flat floor, a rounded roof
                    RiftShape::Wide => {
                        if u < 0.0 {
                            u *= 1.4;
                        }
                        d2 + u * u < 1.0
                    }
                    // a slot that closes towards the top and the bottom
                    _ => d2 < (1.0 - u * u * u * u).max(0.0),
                };
                if inside {
                    sink.carve(rule, x, z, row);
                }
            }
        }
    }
}
