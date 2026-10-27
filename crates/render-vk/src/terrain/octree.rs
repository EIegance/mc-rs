//! The CPU frustum culling of the native terrain (slice VK10, `docs/CLIENT_PERF_VULKAN.md` D4): a region octree, then the section's own
//! bounds.
//!
//! The game keeps a section "visible" for up to 16 frames after it left the view (vanilla's staggered `cullChunks`), so its list holds
//! sections the GPU would clip away. This culls them before a draw is made: a region (8 x 8 columns x 16 sections) is one box, then two
//! levels of 2 x 2 x 2 cells under it (`FrustumOctree` of VulkanMod), then the section's vertex bounds. A box that is entirely inside the
//! frustum needs no test below it, one entirely outside drops everything below it.
//!
//! **Exact.** A section is dropped only when every vertex of it lies beyond one plane of the clip volume (with a margin of a quarter
//! block), where the GPU clips every triangle of it. The nodes' boxes contain the bounds of the sections below them (a section whose
//! bounds do not fit its cell is tested alone), so the tree gives exactly what testing every section would. The tests compare both.

use super::book::{LayerShape, SectionKey};
use super::pass;

/// Blocks beyond a plane before a box counts as outside (rounding in the GPU's clipper, the shader's `f32` positions).
pub const MARGIN: f64 = 0.25;
/// A node box is its cell grown by this many blocks on every side; a section whose vertex bounds stay inside [`FIT`] of its own cell is
/// handled by the tree.
const NODE_SLACK: f64 = 1.0;
/// The most a section's vertices may leave its 16-block cell for the tree to handle it, in blocks (1/1024 units below).
const FIT: f64 = 0.9;
/// Added around a section's vertex bounds: the shader scales a section by 1.000001 about its centre, positions are rounded to 1/1024.
pub const SECTION_SLACK: f64 = 0.01;

/// Where a box is against the frustum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    /// Beyond one plane (with the margin): nothing in it can be seen.
    Out,
    /// Neither entirely in nor out.
    Part,
    /// Within every plane (with the margin).
    In,
}

/// The six planes of a clip volume, normalised, pointing inward: a point is inside when `n . p + d >= 0` for all.
#[derive(Debug, Clone, PartialEq)]
pub struct Frustum {
    planes: [[f64; 4]; 6],
}

impl Frustum {
    /// The frustum of the pass: `proj * model_view` (GL matrices, applied to camera-relative points).
    pub fn new(proj: &[f32; 16], model_view: &[f32; 16]) -> Frustum {
        Frustum::from_clip(&pass::gl_clip(proj, model_view))
    }

    /// The planes of a clip matrix (column-major, `clip = m * (x, y, z, 1)`), by Gribb and Hartmann.
    pub fn from_clip(m: &[f64; 16]) -> Frustum {
        let row = |r: usize| [m[r], m[4 + r], m[8 + r], m[12 + r]];
        let (r0, r1, r2, r3) = (row(0), row(1), row(2), row(3));
        let combo = |a: [f64; 4], b: [f64; 4], sign: f64| {
            let mut p = [0.0; 4];
            for i in 0..4 {
                p[i] = a[i] + sign * b[i];
            }
            let len = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
            // (a plane without a normal does not cut anything)
            if len > 1e-12 && len.is_finite() {
                p.map(|v| v / len)
            } else {
                [0.0, 0.0, 0.0, 1.0]
            }
        };
        Frustum { planes: [combo(r3, r0, 1.0), combo(r3, r0, -1.0), combo(r3, r1, 1.0), combo(r3, r1, -1.0), combo(r3, r2, 1.0), combo(r3, r2, -1.0)] }
    }

    /// The six planes (inward, normalised): `n . p + d >= 0` is inside. The GPU culling (VK11) gets the same ones.
    pub fn planes(&self) -> &[[f64; 4]; 6] {
        &self.planes
    }

    /// Where the box `min..max` is.
    pub fn classify(&self, min: [f64; 3], max: [f64; 3]) -> Class {
        let mut part = false;
        for p in &self.planes {
            let (mut far, mut near) = (p[3], p[3]);
            for a in 0..3 {
                if p[a] >= 0.0 {
                    far += p[a] * max[a];
                    near += p[a] * min[a];
                } else {
                    far += p[a] * min[a];
                    near += p[a] * max[a];
                }
            }
            if far < -MARGIN {
                return Class::Out;
            }
            if near < -MARGIN {
                part = true;
            }
        }
        if part {
            Class::Part
        } else {
            Class::In
        }
    }
}

/// The work of one pass' culling.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CullStats {
    /// Regions met, and those entirely outside.
    pub regions: u32,
    pub regions_out: u32,
    /// Boxes of the tree classified, and sections tested by their own bounds.
    pub node_tests: u32,
    pub section_tests: u32,
}

// the state of a node: 0 not yet known
const UNKNOWN: u8 = 0;
const OUT: u8 = 1;
const PART: u8 = 2;
const IN: u8 = 3;

fn state_of(c: Class) -> u8 {
    match c {
        Class::Out => OUT,
        Class::Part => PART,
        Class::In => IN,
    }
}

/// The cell group the culling tree is built over: a book region (8 x 8 columns) and 16 sections of height (WG-D6: a world with bands has more than
/// one in a column; vanilla is always the one at 0).
type TreeKey = (i32, i32, i32);

fn tree_key(key: SectionKey) -> TreeKey {
    let r = super::book::region_of(key);
    (r.0, key.1 >> 4, r.1)
}

/// The classes of one region's cells, found when first asked.
struct RegionState {
    key: TreeKey,
    l0: u8,
    l1: [u8; 8],
    l2: [u8; 64],
}

/// Cells along an axis at a level (x, y, z), and the sections along an axis in one cell.
const CELLS: [[usize; 3]; 3] = [[1, 1, 1], [2, 2, 2], [4, 4, 4]];
const SECTIONS: [[i32; 3]; 3] = [[8, 16, 8], [4, 8, 4], [2, 4, 2]];

/// The culling of one pass: the frustum, relative to the camera, and the regions' cells classified so far.
pub struct PassCull {
    frustum: Frustum,
    cam: (f64, f64, f64),
    regions: Vec<RegionState>,
    last: usize,
    pub stats: CullStats,
}

impl PassCull {
    pub fn new(frustum: Frustum, cam: (f64, f64, f64)) -> PassCull {
        PassCull { frustum, cam, regions: Vec::new(), last: 0, stats: CullStats::default() }
    }

    fn region_index(&mut self, key: TreeKey) -> usize {
        if self.regions.get(self.last).is_some_and(|r| r.key == key) {
            return self.last;
        }
        let at = match self.regions.iter().position(|r| r.key == key) {
            Some(i) => i,
            None => {
                self.regions.push(RegionState { key, l0: UNKNOWN, l1: [UNKNOWN; 8], l2: [UNKNOWN; 64] });
                self.stats.regions += 1;
                self.regions.len() - 1
            }
        };
        self.last = at;
        at
    }

    /// The box of the cell (`level`, `ix iy iz`) of the region, relative to the camera and grown by [`NODE_SLACK`].
    fn node_box(&self, region: TreeKey, level: usize, i: [usize; 3]) -> ([f64; 3], [f64; 3]) {
        let s = SECTIONS[level];
        let origin = [
            f64::from(region.0 * 8 + i[0] as i32 * s[0]) * 16.0 - self.cam.0,
            f64::from(region.1 * 16 + i[1] as i32 * s[1]) * 16.0 - self.cam.1,
            f64::from(region.2 * 8 + i[2] as i32 * s[2]) * 16.0 - self.cam.2,
        ];
        let size = [f64::from(s[0]) * 16.0, f64::from(s[1]) * 16.0, f64::from(s[2]) * 16.0];
        (origin.map(|v| v - NODE_SLACK), [origin[0] + size[0] + NODE_SLACK, origin[1] + size[1] + NODE_SLACK, origin[2] + size[2] + NODE_SLACK])
    }

    fn classify_node(&mut self, region: TreeKey, level: usize, i: [usize; 3]) -> u8 {
        let (lo, hi) = self.node_box(region, level, i);
        self.stats.node_tests += 1;
        state_of(self.frustum.classify(lo, hi))
    }

    /// The state of the section's cell at `level`, classifying the cells above it first.
    fn cell(&mut self, ri: usize, key: SectionKey, level: usize) -> u8 {
        let region = self.regions[ri].key;
        let local = [(key.0 & 7) as usize, (key.1 & 15) as usize, (key.2 & 7) as usize];
        let cell = |l: usize| [local[0] / SECTIONS[l][0] as usize, local[1] / SECTIONS[l][1] as usize, local[2] / SECTIONS[l][2] as usize];
        let at = |l: usize| {
            let c = cell(l);
            c[0] + CELLS[l][0] * (c[2] + CELLS[l][2] * c[1])
        };
        let mut state = self.regions[ri].l0;
        if state == UNKNOWN {
            state = self.classify_node(region, 0, [0, 0, 0]);
            self.regions[ri].l0 = state;
            if state == OUT {
                self.stats.regions_out += 1;
            }
        }
        if level == 0 || state != PART {
            return state;
        }
        let mut state = self.regions[ri].l1[at(1)];
        if state == UNKNOWN {
            state = self.classify_node(region, 1, cell(1));
            self.regions[ri].l1[at(1)] = state;
        }
        if level == 1 || state != PART {
            return state;
        }
        let mut state = self.regions[ri].l2[at(2)];
        if state == UNKNOWN {
            state = self.classify_node(region, 2, cell(2));
            self.regions[ri].l2[at(2)] = state;
        }
        state
    }

    /// Whether the layer `shape` of the section `key` can be seen: not beyond a plane of the frustum.
    pub fn section_visible(&mut self, key: SectionKey, shape: &LayerShape) -> bool {
        if fits(shape) {
            let ri = self.region_index(tree_key(key));
            // (the deepest state: an `In` or `Out` above is the answer for the whole cell)
            match self.cell(ri, key, 2) {
                OUT => return false,
                IN => return true,
                _ => {}
            }
        }
        self.stats.section_tests += 1;
        let (lo, hi) = self.section_box(key, shape);
        self.frustum.classify(lo, hi) != Class::Out
    }

    fn section_box(&self, key: SectionKey, shape: &LayerShape) -> ([f64; 3], [f64; 3]) {
        let o = [
            f64::from(key.0.wrapping_mul(16)) - self.cam.0,
            f64::from(key.1.wrapping_mul(16)) - self.cam.1,
            f64::from(key.2.wrapping_mul(16)) - self.cam.2,
        ];
        let lo = [0, 1, 2].map(|a| o[a] + f64::from(shape.bounds_min[a]) / 1024.0 - SECTION_SLACK);
        let hi = [0, 1, 2].map(|a| o[a] + f64::from(shape.bounds_max[a]) / 1024.0 + SECTION_SLACK);
        (lo, hi)
    }
}

/// Whether the layer's vertices stay near enough to the section's own 16-block cell for the cells above it to stand for it.
pub fn fits(shape: &LayerShape) -> bool {
    let lo = (-FIT * 1024.0) as i32;
    let hi = ((16.0 + FIT) * 1024.0) as i32;
    (0..3).all(|a| i32::from(shape.bounds_min[a]) >= lo && i32::from(shape.bounds_max[a]) <= hi)
}

/// Every section tested alone (the reference the tree is compared with).
pub fn brute_force_visible(frustum: &Frustum, cam: (f64, f64, f64), key: SectionKey, shape: &LayerShape) -> bool {
    let c = PassCull::new(frustum.clone(), cam);
    let (lo, hi) = c.section_box(key, shape);
    frustum.classify(lo, hi) != Class::Out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small deterministic generator (xorshift64*).
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 >> 12;
            self.0 ^= self.0 << 25;
            self.0 ^= self.0 >> 27;
            self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
        }

        fn unit(&mut self) -> f64 {
            (self.next() >> 11) as f64 / (1u64 << 53) as f64
        }

        fn range(&mut self, lo: f64, hi: f64) -> f64 {
            lo + (hi - lo) * self.unit()
        }

        fn int(&mut self, lo: i32, hi: i32) -> i32 {
            lo + (self.next() % (hi - lo + 1) as u64) as i32
        }
    }

    fn perspective(fov_deg: f32, aspect: f32, n: f32, f: f32) -> [f32; 16] {
        let t = 1.0 / (fov_deg.to_radians() / 2.0).tan();
        let mut m = [0f32; 16];
        m[0] = t / aspect;
        m[5] = t;
        m[10] = (f + n) / (n - f);
        m[11] = -1.0;
        m[14] = 2.0 * f * n / (n - f);
        m
    }

    /// The model-view of a camera with yaw and pitch (the rotation of `orientCamera`), column-major.
    fn look(yaw: f64, pitch: f64) -> [f32; 16] {
        let (sy, cy) = yaw.sin_cos();
        let (sp, cp) = pitch.sin_cos();
        // rotate about x by pitch, then about y by yaw
        let rx = [[1.0, 0.0, 0.0], [0.0, cp, -sp], [0.0, sp, cp]];
        let ry = [[cy, 0.0, sy], [0.0, 1.0, 0.0], [-sy, 0.0, cy]];
        let mut m = [[0.0f64; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                m[i][j] = (0..3).map(|k| rx[i][k] * ry[k][j]).sum();
            }
        }
        let mut out = [0f32; 16];
        for c in 0..3 {
            for r in 0..3 {
                out[c * 4 + r] = m[r][c] as f32;
            }
        }
        out[15] = 1.0;
        out
    }

    fn shape(rng: &mut Rng, nominal: bool) -> LayerShape {
        let mut s = LayerShape { bucket_quads: crate::terrain::vertex::cutout_buckets([0, 0, 0, 0, 0, 0, 1]), ..LayerShape::default() };
        for a in 0..3 {
            let (lo, hi) = if nominal {
                // (up to the slack the tree accepts: a section whose geometry fills its cell's slack decides where the node boxes must end)
                let lo = rng.int(-921, 15 * 1024);
                (lo, rng.int(lo, 17_306))
            } else {
                // some stick out of the cell, beyond what the tree accepts
                let lo = rng.int(-6 * 1024, 15 * 1024);
                (lo, rng.int(lo, 22 * 1024))
            };
            s.bounds_min[a] = lo as i16;
            s.bounds_max[a] = hi as i16;
        }
        s
    }

    #[test]
    fn a_box_in_front_is_part_in_or_out_by_the_planes() {
        let f = Frustum::new(&perspective(70.0, 1.0, 0.05, 256.0), &look(0.0, 0.0));
        // the camera looks down -z
        assert_eq!(f.classify([-1.0, -1.0, -11.0], [1.0, 1.0, -9.0]), Class::In);
        assert_eq!(f.classify([-1.0, -1.0, 9.0], [1.0, 1.0, 11.0]), Class::Out, "behind");
        assert_eq!(f.classify([100.0, -1.0, -11.0], [102.0, 1.0, -9.0]), Class::Out, "far to the side");
        assert_eq!(f.classify([-1.0, -1.0, -400.0], [1.0, 1.0, -300.0]), Class::Out, "beyond the far plane");
        assert_eq!(f.classify([5.0, -1.0, -11.0], [20.0, 1.0, -9.0]), Class::Part, "crossing the side plane");
        assert_eq!(f.classify([-200.0, -200.0, -300.0], [200.0, 200.0, 100.0]), Class::Part, "around the camera");
    }

    #[test]
    fn the_margin_keeps_a_box_that_is_just_beyond_a_plane() {
        let f = Frustum::new(&perspective(90.0, 1.0, 0.05, 256.0), &look(0.0, 0.0));
        // at 90 degrees the right plane is x = -z: a box at x 10.2, z -10 is 0.14 blocks beyond it (inside the margin), 1.4 blocks beyond is out
        assert_ne!(f.classify([10.2, 0.0, -10.0], [10.3, 1.0, -10.0]), Class::Out);
        assert_eq!(f.classify([12.0, 0.0, -10.0], [13.0, 1.0, -10.0]), Class::Out);
    }

    #[test]
    fn the_tree_gives_what_testing_every_section_gives() {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        let mut total = 0;
        let mut visible = 0;
        for round in 0..200 {
            let fov = rng.range(30.0, 110.0) as f32;
            let aspect = rng.range(0.6, 2.4) as f32;
            let far = rng.range(60.0, 400.0) as f32;
            let f = Frustum::new(&perspective(fov, aspect, 0.05, far), &look(rng.range(-3.2, 3.2), rng.range(-1.5, 1.5)));
            // a camera somewhere over a few regions, negative coordinates included
            let cam = (rng.range(-400.0, 400.0), rng.range(0.0, 255.0), rng.range(-400.0, 400.0));
            let mut cull = PassCull::new(f.clone(), cam);
            for _ in 0..600 {
                let key = (rng.int(-20, 20), rng.int(0, 15), rng.int(-20, 20));
                let s = shape(&mut rng, round % 4 != 0);
                let want = brute_force_visible(&f, cam, key, &s);
                assert_eq!(cull.section_visible(key, &s), want, "round {round}, section {key:?}, shape {s:?}");
                total += 1;
                visible += usize::from(want);
            }
            assert!(cull.stats.regions >= 1);
        }
        // the generator exercised both answers
        assert!(visible > total / 50 && visible < total - total / 50, "{visible} of {total}");
    }

    /// WG-D6: sections below 0 and from 16 on (a world with bands) are in cells of their own: the tree gives what testing every section gives.
    #[test]
    fn the_tree_gives_what_testing_every_section_gives_in_a_tall_world() {
        let mut rng = Rng(0xD6D6_D6D6_1234_5678);
        let mut total = 0;
        let mut visible = 0;
        for round in 0..200 {
            let f = Frustum::new(&perspective(rng.range(30.0, 110.0) as f32, rng.range(0.6, 2.4) as f32, 0.05, rng.range(60.0, 500.0) as f32), &look(rng.range(-3.2, 3.2), rng.range(-1.5, 1.5)));
            // the camera anywhere in -128..512
            let cam = (rng.range(-400.0, 400.0), rng.range(-128.0, 512.0), rng.range(-400.0, 400.0));
            let mut cull = PassCull::new(f.clone(), cam);
            for _ in 0..600 {
                let key = (rng.int(-20, 20), rng.int(-8, 31), rng.int(-20, 20));
                let s = shape(&mut rng, round % 4 != 0);
                let want = brute_force_visible(&f, cam, key, &s);
                assert_eq!(cull.section_visible(key, &s), want, "round {round}, section {key:?}, shape {s:?}");
                total += 1;
                visible += usize::from(want);
            }
        }
        assert!(visible > total / 50 && visible < total - total / 50, "{visible} of {total}");
    }

    #[test]
    fn a_region_outside_is_dropped_by_one_test_and_a_region_inside_needs_none_below_it() {
        let f = Frustum::new(&perspective(70.0, 1.0, 0.05, 1024.0), &look(0.0, 0.0));
        // the camera at the origin looking down -z: the region at z -256.. -128 is straight ahead; the one behind it (z 128 ..) is out
        let cam = (0.0, 100.0, 0.0);
        let s = LayerShape { bucket_quads: crate::terrain::vertex::cutout_buckets([0, 0, 0, 0, 0, 0, 1]), bounds_min: [0; 3], bounds_max: [16 * 1024; 3], ..LayerShape::default() };
        let mut cull = PassCull::new(f.clone(), cam);
        for lx in 0..8 {
            for ly in 0..16 {
                for lz in 0..8 {
                    assert!(!cull.section_visible((lx, ly, 16 + lz), &s), "behind the camera");
                }
            }
        }
        assert_eq!(cull.stats.regions, 1);
        assert_eq!(cull.stats.regions_out, 1);
        assert_eq!((cull.stats.node_tests, cull.stats.section_tests), (1, 0), "one box test dropped 1024 sections");
        // a region wholly in view: a small box of sections straight ahead
        let mut cull = PassCull::new(Frustum::new(&perspective(120.0, 1.0, 0.05, 4096.0), &look(0.0, 0.0)), (64.0, 128.0, 700.0));
        assert!(cull.section_visible((3, 7, 3), &s));
        assert_eq!(cull.stats.regions_out, 0);
    }

    /// The clip matrix of an orthographic box (w = 1): `lo..hi` per axis.
    fn ortho(lo: [f64; 3], hi: [f64; 3]) -> Frustum {
        let mut m = [0f64; 16];
        for a in 0..3 {
            m[a * 5] = 2.0 / (hi[a] - lo[a]);
            m[12 + a] = -(hi[a] + lo[a]) / (hi[a] - lo[a]);
        }
        m[15] = 1.0;
        Frustum::from_clip(&m)
    }

    #[test]
    fn the_node_boxes_are_grown_so_that_a_section_in_the_slack_is_not_lost() {
        // the view starts at x = 0; the section (0, 0, 0) has its geometry in x -0.9 .. -0.5: outside by more than the margin
        let f = ortho([0.0, -100.0, -100.0], [500.0, 100.0, 100.0]);
        let mut s = LayerShape { bucket_quads: crate::terrain::vertex::cutout_buckets([0, 0, 0, 0, 0, 0, 1]), bounds_min: [-921, 0, 0], bounds_max: [-512, 4096, 4096], ..LayerShape::default() };
        assert!(fits(&s));
        let mut tree = PassCull::new(f.clone(), (0.0, 0.0, 0.0));
        assert!(!brute_force_visible(&f, (0.0, 0.0, 0.0), (0, 0, 0), &s));
        assert!(!tree.section_visible((0, 0, 0), &s));
        // and one that reaches into the view is seen, by the same cell
        s.bounds_max[0] = 2048;
        assert!(PassCull::new(f, (0.0, 0.0, 0.0)).section_visible((0, 0, 0), &s));
    }

    #[test]
    fn a_section_that_sticks_out_of_its_cell_is_tested_alone() {
        let mut s = LayerShape { bucket_quads: crate::terrain::vertex::cutout_buckets([0, 0, 0, 0, 0, 0, 1]), bounds_min: [0; 3], bounds_max: [16 * 1024; 3], ..LayerShape::default() };
        assert!(fits(&s));
        s.bounds_max[0] = (18 * 1024) as i16;
        assert!(!fits(&s));
        s.bounds_max[0] = 16 * 1024;
        s.bounds_min[1] = -1024;
        assert!(!fits(&s));
    }
}
