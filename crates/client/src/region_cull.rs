//! SOD-19 (`region_cull`, default on): vanilla's `WorldRenderer.cullChunks` flags without a frustum test per render chunk where a
//! whole box is surely in or out. The sections are grouped as regions of 8 x 8 columns x 16 sections (one box test, kept in a
//! small table for the frame), then a column's 16 sections, then 4 sections; only a group that a plane cuts (or that lies within
//! [`Frustum::classify`]'s margin of one) runs `Frustum::is_visible` per section. The flags are identical to the per-section test's:
//! the groups' boxes contain the sections' boxes and the margin covers the `f64` rounding (the tests below check it).

use crate::frustum::{Class, Frustum};
use crate::mesh_queue::bounds;
use std::sync::atomic::{AtomicBool, Ordering};

/// The option `region_cull` (live).
static ENABLED: AtomicBool = AtomicBool::new(true);

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// `MC_REGION_CULL_CHECK=1` (a live proof, off by default): every `Inside` / `Outside` group is tested section by section with vanilla's test too;
/// a difference panics, and the sections checked so far are printed from time to time.
fn check_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var("MC_REGION_CULL_CHECK").is_ok_and(|v| v != "0" && !v.is_empty()))
}

static CHECKED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The columns along one side of a region.
pub const REGION: i32 = 8;

/// The classifier of one frame: the frustum, the camera and the regions seen so far.
pub struct RegionCuller<'a> {
    frustum: &'a Frustum,
    cam: (f64, f64, f64),
    /// Direct-mapped table of the regions' classes (by their coordinates modulo 16).
    table: [Option<((i32, i32), Class)>; 256],
    /// WG-D6: the sections of a column (the lowest index and how many); a region's box spans all of them. Vanilla 0 and 16.
    span: (i32, i32),
}

impl<'a> RegionCuller<'a> {
    pub fn new(frustum: &'a Frustum, cam: (f64, f64, f64)) -> Self {
        Self { frustum, cam, table: [None; 256], span: (0, 16) }
    }

    /// The culler for a world whose columns have the sections `min..min + count`.
    pub fn with_span(mut self, min: i32, count: i32) -> Self {
        self.span = (min, count);
        self
    }

    /// The class of the box of the sections `y0..y1` of the columns `x0..=x1` x `z0..=z1`: the union of those sections' bounds (`mesh_queue::bounds`,
    /// monotonic in the section, so its smallest and largest corners are the group's).
    fn class_of_box(&self, x0: i32, x1: i32, z0: i32, z1: i32, y0: i32, y1: i32) -> Class {
        let lo = bounds((x0, y0, z0)).0;
        let hi = bounds((x1, y1 - 1, z1)).1;
        self.frustum.classify_at(self.cam, lo, hi)
    }

    /// RD80-MOVE-2: the class of the whole region `(rx, rz)` (every section of its 8 x 8 columns), the one `class` gives a full column of the region when
    /// it is not `Straddle`.
    pub fn region_class(&self, rx: i32, rz: i32) -> Class {
        let (min, count) = self.span;
        self.class_of_box(rx * REGION, rx * REGION + REGION - 1, rz * REGION, rz * REGION + REGION - 1, min, min + count)
    }

    /// `class_of` of [`crate::mesh_queue::MeshQueue::cull_classified`]: the sections `y0..y1` of column `(x, z)`.
    pub fn class(&mut self, x: i32, z: i32, y0: i32, y1: i32) -> Class {
        let class = self.class_unchecked(x, z, y0, y1);
        if class != Class::Straddle && check_on() {
            for y in y0..y1 {
                let (lo, hi) = bounds((x, y, z));
                assert_eq!(self.frustum.is_visible(self.cam, lo, hi), class == Class::Inside, "region_cull: {class:?} but section {:?} differs", (x, y, z));
            }
            let n = (y1 - y0) as u64;
            let before = CHECKED.fetch_add(n, Ordering::Relaxed);
            if before / 1_000_000 != (before + n) / 1_000_000 {
                eprintln!("region_cull check: {} sections decided by a group, 0 differ from the per-section test", before + n);
            }
        }
        class
    }

    fn class_unchecked(&mut self, x: i32, z: i32, y0: i32, y1: i32) -> Class {
        // the whole column first through its region (a column lies in one region)
        let (min, count) = self.span;
        if y0 == min && y1 == min + count {
            let (rx, rz) = (x.div_euclid(REGION), z.div_euclid(REGION));
            let slot = (((rx & 15) << 4) | (rz & 15)) as usize;
            let region = match self.table[slot] {
                Some((k, c)) if k == (rx, rz) => c,
                _ => {
                    let c = self.class_of_box(rx * REGION, rx * REGION + REGION - 1, rz * REGION, rz * REGION + REGION - 1, min, min + count);
                    self.table[slot] = Some(((rx, rz), c));
                    c
                }
            };
            if region != Class::Straddle {
                return region;
            }
        }
        self.class_of_box(x, x, z, z, y0, y1)
    }

    /// The per-section test `cull` runs (vanilla's); the tests' reference.
    #[cfg(test)]
    pub fn visible(&self, key: crate::mesh_queue::Key) -> bool {
        let (lo, hi) = bounds(key);
        self.frustum.is_visible(self.cam, lo, hi)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mesh_queue::MeshQueue;

    /// A small deterministic generator (the tests need no `rand`).
    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn f(&mut self, lo: f64, hi: f64) -> f64 {
            lo + (self.next() >> 11) as f64 / (1u64 << 53) as f64 * (hi - lo)
        }
        fn i(&mut self, lo: i32, hi: i32) -> i32 {
            lo + (self.next() % (hi - lo + 1) as u64) as i32
        }
    }

    /// The camera's matrices: `gluPerspective(fov, aspect, 0.05, far)` and the model-view of `yaw` / `pitch` (column-major, as GL).
    fn matrices(fov: f32, aspect: f32, far: f32, yaw: f32, pitch: f32) -> ([f32; 16], [f32; 16]) {
        let near = 0.05f32;
        let f = 1.0 / (fov.to_radians() / 2.0).tan();
        let mut p = [0f32; 16];
        p[0] = f / aspect;
        p[5] = f;
        p[10] = (far + near) / (near - far);
        p[11] = -1.0;
        p[14] = 2.0 * far * near / (near - far);
        let (sp, cp) = pitch.to_radians().sin_cos();
        let (sy, cy) = yaw.to_radians().sin_cos();
        // rotate x by pitch, then y by yaw (row-major product written column-major)
        let rx = [[1.0, 0.0, 0.0], [0.0, cp, -sp], [0.0, sp, cp]];
        let ry = [[cy, 0.0, sy], [0.0, 1.0, 0.0], [-sy, 0.0, cy]];
        let mut m = [0f32; 16];
        for r in 0..3 {
            for c in 0..3 {
                let v: f32 = (0..3).map(|k| rx[r][k] * ry[k][c]).sum();
                m[c * 4 + r] = v;
            }
        }
        m[15] = 1.0;
        (p, m)
    }

    fn random_frustum(r: &mut Rng) -> Frustum {
        let far = [64.0, 128.0, 256.0, 512.0][r.i(0, 3) as usize] as f32;
        let (p, m) = matrices(r.f(30.0, 110.0) as f32, r.f(0.5, 2.5) as f32, far, r.f(0.0, 360.0) as f32, r.f(-90.0, 90.0) as f32);
        Frustum::from_matrices(&p, &m)
    }

    /// Every class the culler gives, for random cameras and windows, agrees with vanilla's per-section test of every section it covers.
    #[test]
    fn classes_agree_with_the_per_section_test() {
        let mut r = Rng(0x9E3779B97F4A7C15);
        let (mut inside, mut outside, mut straddle) = (0u64, 0u64, 0u64);
        for _ in 0..400 {
            let f = random_frustum(&mut r);
            // the camera anywhere (also far from the origin and on chunk edges)
            let cam = match r.i(0, 2) {
                0 => (r.f(-3000.0, 3000.0), r.f(0.0, 255.0), r.f(-3000.0, 3000.0)),
                1 => (r.i(-200, 200) as f64 * 16.0, r.i(0, 255) as f64, r.i(-200, 200) as f64 * 16.0),
                _ => (r.f(-3.0e7, 3.0e7), r.f(0.0, 255.0), r.f(-3.0e7, 3.0e7)),
            };
            let mut c = RegionCuller::new(&f, cam);
            let (cx, cz) = ((cam.0 / 16.0).floor() as i32, (cam.2 / 16.0).floor() as i32);
            let view = r.i(2, 32);
            for x in cx - view..=cx + view {
                for z in cz - view..=cz + view {
                    for (y0, y1) in [(0, 16), (0, 4), (4, 8), (8, 12), (12, 16)] {
                        let class = c.class(x, z, y0, y1);
                        match class {
                            Class::Straddle => straddle += 1,
                            Class::Inside => inside += 1,
                            Class::Outside => outside += 1,
                        }
                        if class == Class::Straddle {
                            continue;
                        }
                        for y in y0..y1 {
                            assert_eq!(c.visible((x, y, z)), class == Class::Inside, "{class:?} but the section {:?} differs (cam {cam:?})", (x, y, z));
                        }
                    }
                }
            }
        }
        assert!(inside > 1000 && outside > 1000 && straddle > 1000, "{inside} {outside} {straddle}");
    }

    /// Boxes touching a plane exactly (an axis-aligned view whose planes pass through section corners) are never decided wrongly.
    #[test]
    fn boundary_boxes_are_left_to_the_section_test() {
        // looking down -z with a 90 degree view: the planes are x = +-z-ish; sweep the camera over sub-block offsets so planes meet corners
        let (p, m) = matrices(90.0, 1.0, 256.0, 0.0, 0.0);
        let f = Frustum::from_matrices(&p, &m);
        let mut n = 0;
        for ox in -40..=40 {
            for oz in -40..=40 {
                let cam = (ox as f64 * 0.5, 64.0, oz as f64 * 0.5);
                let mut c = RegionCuller::new(&f, cam);
                for x in -10..10 {
                    for z in -10..10 {
                        let class = c.class(x, z, 0, 16);
                        if class != Class::Straddle {
                            n += 1;
                            for y in 0..16 {
                                assert_eq!(c.visible((x, y, z)), class == Class::Inside);
                            }
                        }
                    }
                }
            }
        }
        assert!(n > 1000);
    }

    /// Non-finite planes decide nothing.
    #[test]
    fn nan_planes_are_left_to_the_section_test() {
        let (mut p, m) = matrices(70.0, 1.0, 256.0, 10.0, 5.0);
        p[0] = f32::NAN;
        let f = Frustum::from_matrices(&p, &m);
        let mut c = RegionCuller::new(&f, (0.0, 64.0, 0.0));
        for x in -4..4 {
            assert_eq!(c.class(x, 0, 0, 16), Class::Straddle);
        }
    }

    /// The flags `cull_classified` leaves are the ones `cull` leaves, frame after frame (the 1/16 re-test and the sections' states included),
    /// over a moving camera, with some sections compiled empty.
    #[test]
    fn the_flags_after_many_frames_are_identical() {
        flags_agree(0, 16);
    }

    /// WG-D6: the same over a tall column (sections -8..32), the camera anywhere in it.
    #[test]
    fn the_flags_of_a_tall_column_are_identical() {
        flags_agree(-8, 40);
    }

    fn flags_agree(smin: i32, rows: i32) {
        let mut r = Rng(0x1234_5678_9ABC_DEF1);
        for view in [4, 8, 16] {
            let count = view * 2 + 1;
            let (mut a, mut b) = (MeshQueue::new(count), MeshQueue::new(count));
            a.set_span(smin, rows);
            b.set_span(smin, rows);
            let mut cols = Vec::new();
            for x in -view..=view {
                for z in -view..=view {
                    cols.push((x, z));
                    for y in smin..smin + rows {
                        // (some sections end up empty: compiled with both layers empty)
                        if (x * 31 + y * 17 + z * 7).rem_euclid(5) == 0 {
                            a.compiled((x, y, z), true);
                            b.compiled((x, y, z), true);
                        }
                    }
                }
            }
            let mut cam = (0.5f64, 70.0f64, 0.5f64);
            let mut yaw = 0.0f64;
            for frame in 0..120 {
                cam.0 += r.f(-1.0, 1.0);
                cam.2 += r.f(-1.0, 1.0);
                // (a tall world: the camera moves through the whole column)
                if rows > 16 {
                    cam.1 = r.f(f64::from(smin * 16), f64::from((smin + rows) * 16));
                }
                yaw += r.f(-30.0, 30.0);
                let (p, m) = matrices(70.0, 1.6, 16.0 * view as f32 * 2.0, yaw as f32, r.f(-60.0, 60.0) as f32);
                let f = Frustum::from_matrices(&p, &m);
                a.cull(cols.iter().flat_map(|&(x, z)| (smin..smin + rows).map(move |y| (x, y, z))), |(x, y, z)| {
                    let (lo, hi) = bounds((x, y, z));
                    f.is_visible(cam, lo, hi)
                });
                let mut rc = RegionCuller::new(&f, cam).with_span(smin, rows);
                let mut straddled = 0u64;
                let mut tested = 0u64;
                b.cull_classified(cols.iter().copied(), |x, z, y0, y1| rc.class(x, z, y0, y1), |k| {
                    tested += 1;
                    straddled += 1;
                    let (lo, hi) = bounds(k);
                    f.is_visible(cam, lo, hi)
                });
                for &(x, z) in &cols {
                    for y in smin..smin + rows {
                        assert_eq!(a.is_visible((x, y, z)), b.is_visible((x, y, z)), "view {view} frame {frame} section {:?}", (x, y, z));
                    }
                }
                let _ = (tested, straddled);
            }
        }
    }
}
