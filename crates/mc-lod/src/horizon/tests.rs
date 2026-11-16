use super::*;

struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn f(&mut self) -> f64 {
        (self.next() % 1_000_000) as f64 / 1_000_000.0
    }
    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.f()
    }
}

fn hash2(seed: u64, x: i64, z: i64) -> f64 {
    let mut h = seed ^ (x as u64).wrapping_mul(0x9E3779B97F4A7C15) ^ (z as u64).wrapping_mul(0xC2B2AE3D27D4EB4F);
    h ^= h >> 29;
    h = h.wrapping_mul(0xBF58476D1CE4E5B9);
    h ^= h >> 32;
    (h % 10_000) as f64 / 10_000.0
}

fn noise(seed: u64, x: f64, z: f64) -> f64 {
    let (x0, z0) = (x.floor(), z.floor());
    let (fx, fz) = (x - x0, z - z0);
    let (sx, sz) = (fx * fx * (3.0 - 2.0 * fx), fz * fz * (3.0 - 2.0 * fz));
    let (a, b, c, d) = (hash2(seed, x0 as i64, z0 as i64), hash2(seed, x0 as i64 + 1, z0 as i64), hash2(seed, x0 as i64, z0 as i64 + 1), hash2(seed, x0 as i64 + 1, z0 as i64 + 1));
    (a + (b - a) * sx) * (1.0 - sz) + (c + (d - c) * sx) * sz
}

/// Block columns of a square world of `2 * half` blocks: rolling hills, ridges, and a few single-column spikes and pits.
struct Terrain {
    half: i32,
    h: Vec<i16>,
}

impl Terrain {
    fn new(seed: u64, half: i32, amp: f64) -> Terrain {
        let w = (2 * half) as usize;
        let mut h = vec![0i16; w * w];
        let mut r = Lcg(seed ^ 0x1234);
        for z in 0..w {
            for x in 0..w {
                let (fx, fz) = (x as f64, z as f64);
                let v = 70.0 + amp * (noise(seed, fx / 220.0, fz / 220.0) - 0.5) * 2.0 + amp * 0.35 * (noise(seed + 1, fx / 70.0, fz / 70.0) - 0.5) * 2.0 + amp * 0.12 * (noise(seed + 2, fx / 17.0, fz / 17.0) - 0.5) * 2.0;
                let ridge = (1.0 - (2.0 * noise(seed + 3, fx / 150.0, fz / 150.0) - 1.0).abs()).powi(6) * amp * 1.5;
                h[z * w + x] = (v + ridge).clamp(1.0, 250.0) as i16;
            }
        }
        for _ in 0..40 {
            let (x, z) = (r.next() as usize % w, r.next() as usize % w);
            h[z * w + x] = if r.next().is_multiple_of(2) { 240 } else { 2 };
        }
        Terrain { half, h }
    }
    fn at(&self, x: i32, z: i32) -> i16 {
        let w = 2 * self.half;
        let (x, z) = (x + self.half, z + self.half);
        if x < 0 || z < 0 || x >= w || z >= w {
            return 0;
        }
        self.h[(z * w + x) as usize]
    }
    /// The exact field of the chunks of the world: `lo` = the minimum, `hi` = the maximum of the cell.
    fn field(&self) -> HeightField {
        let mut f = HeightField::new();
        let cells = self.half / 16;
        for cz in -cells..cells {
            for cx in -cells..cells {
                let (mut lo, mut hi) = (i16::MAX, i16::MIN);
                for z in 0..16 {
                    for x in 0..16 {
                        let v = self.at(cx * 16 + x, cz * 16 + z);
                        lo = lo.min(v);
                        hi = hi.max(v);
                    }
                }
                f.set_cell(cx, cz, lo, hi);
            }
        }
        f
    }
}

/// Block-exact: is the segment from `e` to the top face of column `(tx, tz)` unobstructed? A column blocks when the ray is below its top anywhere
/// inside it (the target column itself does not count: the ray ends on its top).
fn visible(t: &Terrain, e: [f64; 3], tx: i32, tz: i32) -> bool {
    let ty = f64::from(t.at(tx, tz));
    let (px, pz) = (f64::from(tx) + 0.5, f64::from(tz) + 0.5);
    let (dx, dz, dy) = (px - e[0], pz - e[2], ty - e[1]);
    let (mut cx, mut cz) = (e[0].floor() as i32, e[2].floor() as i32);
    let (sx, sz) = (if dx > 0.0 { 1 } else { -1 }, if dz > 0.0 { 1 } else { -1 });
    let tdx = if dx == 0.0 { f64::INFINITY } else { (1.0 / dx).abs() };
    let tdz = if dz == 0.0 { f64::INFINITY } else { (1.0 / dz).abs() };
    let mut tmx = if dx == 0.0 {
        f64::INFINITY
    } else if sx > 0 {
        (f64::from(cx) + 1.0 - e[0]) / dx
    } else {
        (f64::from(cx) - e[0]) / dx
    };
    let mut tmz = if dz == 0.0 {
        f64::INFINITY
    } else if sz > 0 {
        (f64::from(cz) + 1.0 - e[2]) / dz
    } else {
        (f64::from(cz) - e[2]) / dz
    };
    let mut t_in = 0.0f64;
    loop {
        if (cx, cz) == (tx, tz) {
            return true;
        }
        let t_out = tmx.min(tmz).min(1.0);
        let y_in = e[1] + dy * t_in;
        let y_out = e[1] + dy * t_out;
        if y_in.min(y_out) < f64::from(t.at(cx, cz)) - 1e-9 {
            return false;
        }
        if t_out >= 1.0 {
            return true;
        }
        if tmx < tmz {
            cx += sx;
            tmx += tdx;
        } else {
            cz += sz;
            tmz += tdz;
        }
        t_in = t_out;
    }
}

/// Rectangle (relative to the eye cell's corner) and `hi` of the aligned node of `size` cells that holds cell `(cx, cz)`.
fn node_of(hz: &Horizon, ecx: i32, ecz: i32, cx: i32, cz: i32, size: i32) -> ([f32; 4], i16) {
    let (x0, z0) = (cx.div_euclid(size) * size, cz.div_euclid(size) * size);
    let hi = hz.hi_of_chunks(i64::from(x0), i64::from(z0), i64::from(x0 + size), i64::from(z0 + size));
    let rel = |c: i32, e: i32| ((c - e) * CELL) as f32;
    ([rel(x0, ecx), rel(z0, ecz), rel(x0 + size, ecx), rel(z0 + size, ecz)], hi)
}

/// The property of the module: no point a block-exact ray from any eye of the hull reaches lies in a node that is `Hidden`, and the margin is not negative.
#[test]
fn no_point_a_block_exact_ray_reaches_is_hidden() {
    let mut hidden_nodes = 0u64;
    let mut nodes = 0u64;
    let mut rays = 0u64;
    let (mut blocked, mut blocked_hidden) = (0u64, 0u64);
    for (seed, amp) in [(1u64, 30.0), (2, 60.0), (3, 90.0), (4, 45.0), (5, 120.0), (6, 20.0)] {
        let t = Terrain::new(seed, 560, amp);
        let f = t.field();
        let mut r = Lcg(seed * 77);
        for _eye_i in 0..14 {
            let (ex, ez) = (r.range(-200.0, 200.0), r.range(-200.0, 200.0));
            let ground = f64::from(t.at(ex.floor() as i32, ez.floor() as i32));
            let ey = ground + r.range(1.6, 40.0);
            let (ecx, ecz) = ((ex / 16.0).floor() as i32, (ez / 16.0).floor() as i32);
            let win = f.window(ecx, ecz, 33);
            let eye_rel = [(ex - f64::from(ecx * 16)) as f32, ey as f32, (ez - f64::from(ecz * 16)) as f32];
            let hz = sweep(&win, eye_rel);
            // eyes of the hull: the sweep's own, then random ones within 8 blocks and the vertical interval
            for hull_i in 0..6 {
                let (hx, hz_, hy) = if hull_i == 0 {
                    (ex, ez, ey)
                } else {
                    let a = r.range(0.0, std::f64::consts::TAU);
                    let d = r.range(0.0, f64::from(HULL)) * if hull_i > 3 { 1.0 } else { r.f().sqrt() };
                    (ex + a.cos() * d, ez + a.sin() * d, ey + r.range(-f64::from(EYE_DOWN), f64::from(EYE_UP)))
                };
                if hy <= f64::from(t.at(hx.floor() as i32, hz_.floor() as i32)) + 0.01 {
                    continue; // (inside the ground: not an eye)
                }
                for _ in 0..120 {
                    let a = r.range(0.0, std::f64::consts::TAU);
                    let d = r.range(60.0, 520.0);
                    let (tx, tz) = ((ex + a.cos() * d).floor() as i32, (ez + a.sin() * d).floor() as i32);
                    if tx.abs() >= 550 || tz.abs() >= 550 {
                        continue;
                    }
                    let vis = visible(&t, [hx, hy, hz_], tx, tz);
                    let (cx, cz) = (tx.div_euclid(16), tz.div_euclid(16));
                    for size in [1, 2, 4, 8] {
                        let (rect, hi) = node_of(&hz, ecx, ecz, cx, cz, size);
                        nodes += 1;
                        let c = hz.classify(rect, hi);
                        hidden_nodes += u64::from(c == Vis::Hidden);
                        if size == 1 && !vis {
                            blocked += 1;
                            blocked_hidden += u64::from(c == Vis::Hidden);
                        }
                        if vis {
                            rays += 1;
                            assert_ne!(c, Vis::Hidden, "seed {seed} eye ({hx:.1}, {hy:.1}, {hz_:.1}) sees ({tx}, {tz}) but its node of {size} cells is Hidden");
                            if let Some(m) = hz.margin(rect, hi) {
                                assert!(m >= -1e-5, "seed {seed} eye ({hx:.1}, {hy:.1}, {hz_:.1}) sees ({tx}, {tz}): margin {m} of the {size}-cell node is negative");
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(rays > 1000, "the test sees something: {rays}");
    // (and the field is useful: a good part of the random nodes of rolling hills is hidden)
    assert!(hidden_nodes * 100 > nodes, "{hidden_nodes} of {nodes} nodes hidden; of {blocked} blocked single cells {blocked_hidden} found");
}

#[test]
fn flat_land_hides_nothing_and_a_wall_hides_what_is_behind_it() {
    let mut f = HeightField::new();
    let cells = 20;
    for cz in -cells..cells {
        for cx in -cells..cells {
            // a wall of 60 blocks along x = +8 cells, 7 cells thick (the erosion removes what is under 5), over land at 64
            let wall = (8..15).contains(&cx);
            f.set_cell(cx, cz, if wall { 120 } else { 64 }, if wall { 124 } else { 64 });
        }
    }
    let win = f.window(0, 0, 18);
    let hz = sweep(&win, [8.0, 66.0, 8.0]);
    let rect = |cx: i32, cz: i32| [(cx * CELL) as f32, (cz * CELL) as f32, ((cx + 1) * CELL) as f32, ((cz + 1) * CELL) as f32];
    // low land behind the wall is hidden, the wall itself and land beside it are not
    assert_eq!(hz.classify(rect(17, 0), 64), Vis::Hidden);
    assert_eq!(hz.classify(rect(10, 0), 124), Vis::Seen);
    assert_eq!(hz.classify(rect(5, 0), 64), Vis::Seen);
    assert_eq!(hz.classify(rect(-12, 0), 64), Vis::Seen, "the other side is open");
    assert_eq!(hz.classify(rect(17, 0), 230), Vis::Seen, "a tall mountain behind it shows over it");
    // flat land alone: nothing hidden
    let mut flat = HeightField::new();
    for cz in -cells..cells {
        for cx in -cells..cells {
            flat.set_cell(cx, cz, 64, 64);
        }
    }
    let hz = sweep(&flat.window(0, 0, 18), [8.0, 66.0, 8.0]);
    for (cx, cz) in [(5, 5), (10, 0), (-14, 3), (0, 17)] {
        assert_ne!(hz.classify(rect(cx, cz), 64), Vis::Hidden, "flat land {cx},{cz}");
    }
}

#[test]
fn unknown_cells_and_odd_eyes_are_seen_and_never_panic() {
    let f = HeightField::new();
    let hz = sweep(&f.window(3, -4, 10), [0.0, 70.0, 0.0]);
    assert_eq!(hz.classify([100.0, 100.0, 132.0, 132.0], UNKNOWN_HI), Vis::Seen);
    assert_eq!(hz.classify([100.0, 100.0, 132.0, 132.0], 64), Vis::Seen, "no occluders known");
    // the eye inside the rectangle, a rectangle outside the window, a zero-radius window
    assert_eq!(hz.classify([-8.0, -8.0, 8.0, 8.0], 64), Vis::Seen);
    assert_eq!(hz.classify([9000.0, 9000.0, 9032.0, 9032.0], 64), Vis::Seen);
    let hz0 = sweep(&f.window(0, 0, 0), [1.0, 70.0, 1.0]);
    assert_eq!(hz0.classify([100.0, 100.0, 132.0, 132.0], 64), Vis::Seen);
    assert_eq!(hz0.hi_of_chunks(5, 5, 7, 7), UNKNOWN_HI);
    // negative cell coordinates address the right tile
    let mut g = HeightField::new();
    g.set_cell(-1, -33, 10, 20);
    assert_eq!(g.cell(-1, -33), (10, 20));
    assert_eq!(g.cell(-2, -33), (UNKNOWN_LO, UNKNOWN_HI));
    assert_eq!(g.tiles(), 1);
}

#[test]
fn seed_heights_make_conservative_cells() {
    // a valley between two samples is not in the samples: the neighbours' minimum and the margin keep `lo` under it
    let n = 32usize;
    let mut h = vec![(100u16, 100u16); n * n];
    h[10 * n + 10] = (90, 90);
    let t = Tile::from_heights(&h, 63);
    let at = |x: usize, z: usize| (t.lo[z * n + x], t.hi[z * n + x]);
    for (x, z) in [(9usize, 9usize), (10, 10), (11, 11), (9, 11)] {
        assert!(at(x, z).0 <= 90 - 8, "cell {x},{z}: lo {}", at(x, z).0);
    }
    assert_eq!(at(20, 20).0, 100 - 8);
    assert_eq!(at(20, 20).1, 100 + TREE_ALLOWANCE as i16);
    // border cells lose another 8
    assert!(at(0, 5).0 < at(20, 20).0);
    // water does not occlude: under the sea the sea floor counts
    let sea = vec![(40u16, 63u16); n * n];
    let t = Tile::from_heights(&sea, 63);
    assert_eq!(t.lo[16 * n + 16], 40 - 8);
}

#[test]
fn an_eye_under_the_ground_is_lifted_to_the_surface() {
    let mut f = HeightField::new();
    for cz in -4..4 {
        for cx in -4..4 {
            f.set_cell(cx, cz, 70, 80);
        }
    }
    let w = f.window(0, 0, 3);
    assert!(w.underground(40.0));
    assert!(!w.underground(75.0));
    assert!(w.sweep_height(40.0) > 70.0);
    assert_eq!(w.sweep_height(75.0), 75.0);
    assert!(!HeightField::new().window(0, 0, 3).underground(10.0), "unknown ground is never underground");
}
