//! CULL-FACES: the faces `face_hidden` leaves out are exactly the ones no viewer outside the blocks can see. Built structures of partial blocks are meshed with the
//! option off and on; the "on" mesh is a part of the "off" one, a ray from the open air meets the same first surface in both, and each class of removal is seen.

use super::*;
use crate::atlas::Sprite;
use std::collections::HashMap;

const W: i32 = 16;
const H: i32 = 8;

/// A box of blocks: a cell outside it is air.
struct Grid {
    cells: HashMap<(i32, i32, i32), (i32, i32)>,
}

impl Grid {
    fn new() -> Self {
        Self { cells: HashMap::new() }
    }
    fn set(&mut self, x: i32, y: i32, z: i32, id: i32, meta: i32) -> &mut Self {
        self.cells.insert((x, y, z), (id, meta));
        self
    }
}

impl BlockView for Grid {
    fn get_block(&self, x: i32, y: i32, z: i32) -> i32 {
        self.cells.get(&(x, y, z)).map_or(0, |c| c.0)
    }
    fn get_metadata(&self, x: i32, y: i32, z: i32) -> i32 {
        self.cells.get(&(x, y, z)).map_or(0, |c| c.1)
    }
    fn comparator_output(&self, _: i32, _: i32, _: i32) -> i32 {
        0
    }
    fn light_color(&self, x: i32, y: i32, z: i32, block_light: i32) -> i32 {
        (3 + (x + 2 * y + 3 * z).rem_euclid(5)) << 20 | block_light.max(2) << 4
    }
    fn biome(&self, _: i32, _: i32) -> &'static Biome {
        Biome::get(1)
    }
    fn raw_brightness(&self, _: i32, _: i32, _: i32) -> i32 {
        11
    }
}

type Quad = [u32; 32];

/// Every cell of the grid meshed the way a section is: `tesselate_in_world`, the quads in the order they came.
fn mesh(g: &Grid, cull: bool, fancy: bool) -> Vec<Quad> {
    let atlas = Atlas::test_atlas(8, 8, vec![Sprite::test_sprite("missingno", 0, 0, 4)]);
    let colors = Colormaps { grass: vec![0xFFFFFF; 65536], foliage: vec![0xFFFFFF; 65536] };
    CULL_FACES_TEST.with(|c| c.set(Some(cull)));
    let mut r = BlockRenderer::new(g, &atlas, &colors, fancy, 2);
    CULL_FACES_TEST.with(|c| c.set(None));
    assert_eq!(r.cull_faces, cull);
    r.tess.begin();
    let mut keys: Vec<_> = g.cells.keys().copied().collect();
    keys.sort();
    for (x, y, z) in keys {
        r.tesselate_in_world(g.get_block(x, y, z), x, y, z);
    }
    let t = r.tess.take();
    assert_eq!(t.vertex_count % 4, 0);
    t.data.chunks_exact(32).map(|q| <Quad>::try_from(q).unwrap()).collect()
}

fn corners(q: &Quad) -> [[f64; 3]; 4] {
    [0, 1, 2, 3].map(|i| [0, 1, 2].map(|k| f32::from_bits(q[i * 8 + k]) as f64))
}

/// The quads of `all` that `kept` does not have (a multiset difference).
fn removed(all: &[Quad], kept: &[Quad]) -> Vec<Quad> {
    let mut left: HashMap<Quad, usize> = HashMap::new();
    for q in kept {
        *left.entry(*q).or_default() += 1;
    }
    let mut out = Vec::new();
    for q in all {
        match left.get_mut(q) {
            Some(n) if *n > 0 => *n -= 1,
            _ => out.push(*q),
        }
    }
    out
}

/// The corners of a quad's rectangle: (axis it is flat on, plane, [min, max] of the other two) - None when it is not axis-aligned.
fn flat(q: &Quad) -> Option<(usize, f64, [f64; 4])> {
    let c = corners(q);
    let a = (0..3).find(|&a| c.iter().all(|p| p[a] == c[0][a]))?;
    let (b, d) = ((a + 1) % 3, (a + 2) % 3);
    let m = |k: usize, f: fn(f64, f64) -> f64, init: f64| c.iter().fold(init, |s, p| f(s, p[k]));
    Some((a, c[0][a], [m(b, f64::min, 1e9), m(b, f64::max, -1e9), m(d, f64::min, 1e9), m(d, f64::max, -1e9)]))
}

/// The first front-facing quad a ray meets: (distance, the quads at that distance). A front face is one whose normal turns toward the ray's origin.
fn first_hit(quads: &[Quad], o: [f64; 3], d: [f64; 3]) -> Option<(f64, Vec<Quad>)> {
    let mut best: Option<(f64, Vec<Quad>)> = None;
    let sub = |a: [f64; 3], b: [f64; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let cross = |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    for q in quads {
        let c = corners(q);
        let n = cross(sub(c[1], c[0]), sub(c[2], c[0]));
        if dot(n, d) >= 0.0 {
            continue;
        }
        for tri in [[0, 1, 2], [0, 2, 3]] {
            let (v0, v1, v2) = (c[tri[0]], c[tri[1]], c[tri[2]]);
            let (e1, e2) = (sub(v1, v0), sub(v2, v0));
            let p = cross(d, e2);
            let det = dot(e1, p);
            if det.abs() < 1e-12 {
                continue;
            }
            let t0 = sub(o, v0);
            let u = dot(t0, p) / det;
            let qv = cross(t0, e1);
            let v = dot(d, qv) / det;
            let t = dot(e2, qv) / det;
            if u < 0.0 || v < 0.0 || u + v > 1.0 || t <= 1e-9 {
                continue;
            }
            let mut replace = true;
            if let Some((bt, set)) = best.as_mut() {
                if (t - *bt).abs() < 1e-6 {
                    set.push(*q);
                    replace = false;
                } else if t > *bt {
                    replace = false;
                }
            }
            if replace {
                best = Some((t, vec![*q]));
            }
            break;
        }
    }
    best.map(|(t, mut s)| {
        s.sort();
        s.dedup();
        (t, s)
    })
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
}

/// A floor of stone and, above it, a dense random pile of the blocks CULL-FACES treats (and some it must not): slabs, stairs, fences, doors, repeaters, anvils, hoppers, walls,
/// snow, trapdoors, glass, leaves and stone.
fn pile(seed: u64) -> Grid {
    let mut rng = Rng(seed | 1);
    let mut g = Grid::new();
    for x in 0..W {
        for z in 0..W {
            g.set(x, 0, z, 1, 0);
        }
    }
    for x in 0..W {
        for z in 0..W {
            let mut y = 1;
            while y < H {
                let r = rng.below(100);
                match r {
                    0..=17 => {
                        g.set(x, y, z, 1, 0);
                    }
                    18..=29 => {
                        g.set(x, y, z, [44, 126][rng.below(2) as usize], (rng.below(8) | rng.below(2) * 8) as i32);
                    }
                    30..=43 => {
                        g.set(x, y, z, [53, 67, 109, 156][rng.below(4) as usize], rng.below(8) as i32);
                    }
                    44..=51 => {
                        g.set(x, y, z, [85, 85, 113][rng.below(3) as usize], 0);
                    }
                    52..=55 if y + 1 < H => {
                        let m = rng.below(4) as i32;
                        g.set(x, y, z, 64, m);
                        g.set(x, y + 1, z, 64, 8 | rng.below(2) as i32);
                        y += 1;
                    }
                    56..=60 => {
                        g.set(x, y, z, [93, 94, 149, 150][rng.below(4) as usize], rng.below(16) as i32);
                    }
                    61..=63 => {
                        g.set(x, y, z, [145, 154, 139][rng.below(3) as usize], rng.below(12) as i32);
                    }
                    64..=66 => {
                        g.set(x, y, z, 78, rng.below(8) as i32);
                    }
                    67..=69 => {
                        g.set(x, y, z, 96, rng.below(16) as i32);
                    }
                    70..=73 => {
                        g.set(x, y, z, [20, 18, 79][rng.below(3) as usize], rng.below(4) as i32);
                    }
                    _ => {}
                }
                y += 1;
            }
        }
    }
    g
}

/// Whether the block at the cell is one a viewer can stand in (the air).
fn is_air(g: &Grid, p: [f64; 3]) -> bool {
    g.get_block(p[0].floor() as i32, p[1].floor() as i32, p[2].floor() as i32) == 0
}

#[test]
fn the_culled_mesh_is_a_part_of_the_full_one_and_shows_the_same_first_surface() {
    let (mut all_n, mut kept_n, mut rays, mut hits) = (0usize, 0usize, 0, 0);
    for seed in 1..=6u64 {
        let g = pile(seed * 0x9E37_79B9_7F4A_7C15);
        for fancy in [true, false] {
            let full = mesh(&g, false, fancy);
            let culled = mesh(&g, true, fancy);
            assert!(culled.len() <= full.len());
            // every quad that is kept is one the full mesh has, and the ones left out are the whole difference
            let gone = removed(&full, &culled);
            assert_eq!(gone.len(), full.len() - culled.len(), "seed {seed}: the culled mesh holds a quad the full one does not");
            assert!(!gone.is_empty(), "seed {seed}: nothing was left out of a dense pile");
            all_n += full.len();
            kept_n += culled.len();
            // rays from the air: the first front face is the same one, at the same distance
            let mut rng = Rng(seed ^ 0xABCDEF1234567);
            for _ in 0..4000 {
                let o = [rng.unit() * W as f64, 1.0 + rng.unit() * (H - 1) as f64, rng.unit() * W as f64];
                if !is_air(&g, o) {
                    continue;
                }
                let (a, b, c) = (rng.unit() * 2.0 - 1.0, rng.unit() * 2.0 - 1.0, rng.unit() * 2.0 - 1.0);
                let len = (a * a + b * b + c * c).sqrt();
                if len < 0.05 {
                    continue;
                }
                let d = [a / len, b / len, c / len];
                let (x, y) = (first_hit(&full, o, d), first_hit(&culled, o, d));
                rays += 1;
                hits += x.is_some() as usize;
                match (x, y) {
                    (None, None) => {}
                    (Some(x), Some(y)) => {
                        assert!((x.0 - y.0).abs() < 1e-6, "seed {seed} ray {o:?} -> {d:?}: the first surface is at {} in the full mesh, {} in the culled one", x.0, y.0);
                        assert_eq!(x.1, y.1, "seed {seed} ray {o:?} -> {d:?}: other quads at the first surface");
                    }
                    (x, y) => panic!("seed {seed} ray {o:?} -> {d:?}: {:?} / {:?}", x.map(|v| v.0), y.map(|v| v.0)),
                }
            }
        }
    }
    eprintln!("[face_cull] {all_n} quads, {kept_n} kept ({:.1} % left out); {rays} rays, {hits} hit a surface", 100.0 * (all_n - kept_n) as f64 / all_n as f64);
    assert!(rays > 8_000 && hits > rays / 2);
}

/// The quads that culling leaves out of a small build.
fn gone(g: &Grid) -> Vec<Quad> {
    removed(&mesh(g, false, true), &mesh(g, true, true))
}

fn stone_around(g: &mut Grid, x: i32, y: i32, z: i32, sides: &[(i32, i32, i32)]) {
    for (dx, dy, dz) in sides {
        g.set(x + dx, y + dy, z + dz, 1, 0);
    }
}

#[test]
fn a_slab_on_stone_loses_its_underside_and_a_hanging_one_its_top() {
    let mut g = Grid::new();
    g.set(5, 5, 5, 1, 0).set(5, 6, 5, 44, 0);
    let q = gone(&g);
    assert_eq!(q.len(), 1);
    assert_eq!(flat(&q[0]).map(|f| (f.0, f.1)), Some((1, 6.0)), "the slab's bottom, at y 6");
    let mut g = Grid::new();
    g.set(5, 5, 5, 1, 0).set(5, 4, 5, 44, 8);
    let q = gone(&g);
    assert_eq!(q.len(), 1);
    assert_eq!(flat(&q[0]).map(|f| (f.0, f.1)), Some((1, 5.0)), "the top slab's top, at y 5");
    // on air nothing goes; a slab on a slab of the same kind is vanilla's already
    let mut g = Grid::new();
    g.set(5, 5, 5, 44, 0);
    assert!(gone(&g).is_empty());
    // a hanging slab with a bottom slab on it: the two faces on their shared wall look into each other
    let mut g = Grid::new();
    g.set(5, 5, 5, 44, 8).set(5, 6, 5, 44, 0);
    assert_eq!(gone(&g).len(), 2);
    // a bottom slab on a bottom slab leaves a gap of half a block between them: nothing is hidden
    let mut g = Grid::new();
    g.set(5, 5, 5, 44, 0).set(5, 6, 5, 44, 0);
    assert!(gone(&g).is_empty(), "{:?}", gone(&g).iter().map(flat).collect::<Vec<_>>());
}

#[test]
fn a_fence_loses_its_caps_against_stone_and_the_rail_ends_that_meet() {
    let mut g = Grid::new();
    g.set(5, 5, 5, 85, 0);
    stone_around(&mut g, 5, 5, 5, &[(0, 1, 0), (0, -1, 0)]);
    assert_eq!(gone(&g).len(), 2, "the post's top and bottom");
    // two fences side by side: the rail ends at the shared wall go, 4 of them (2 rails each side)
    let mut g = Grid::new();
    g.set(5, 5, 5, 85, 0).set(6, 5, 5, 85, 0);
    let q = gone(&g);
    assert_eq!(q.len(), 4, "{:?}", q.iter().map(flat).collect::<Vec<_>>());
    assert!(q.iter().all(|q| flat(q).is_some_and(|f| f.0 == 0 && f.1 == 6.0)));
    // an oak fence and a nether fence do not connect: nothing to leave out
    let mut g = Grid::new();
    g.set(5, 5, 5, 85, 0).set(6, 5, 5, 113, 0);
    assert!(gone(&g).is_empty());
    // a fence against stone beside it: its rail end
    let mut g = Grid::new();
    g.set(5, 5, 5, 85, 0).set(6, 5, 5, 1, 0);
    assert_eq!(gone(&g).len(), 2);
}

#[test]
fn stairs_side_by_side_lose_the_sides_of_their_base() {
    let mut g = Grid::new();
    g.set(5, 5, 5, 53, 0).set(6, 5, 5, 53, 0);
    let q = gone(&g);
    // each stair's base slab side at the shared wall (the step's side is kept: its shape depends on cells two blocks away)
    assert_eq!(q.len(), 2, "{:?}", q.iter().map(flat).collect::<Vec<_>>());
    // a stair beside a bottom slab loses its base side too (the slab's own side is covered by the base of the stair)
    let mut g = Grid::new();
    g.set(5, 5, 5, 53, 0).set(6, 5, 5, 44, 0);
    assert_eq!(gone(&g).len(), 2);
}

#[test]
fn a_door_in_a_stone_wall_loses_its_edges_and_its_foot() {
    let mut g = Grid::new();
    g.set(5, 5, 5, 64, 0).set(5, 6, 5, 64, 8);
    stone_around(&mut g, 5, 5, 5, &[(0, 0, -1), (0, 0, 1), (0, 1, -1), (0, 1, 1), (0, -1, 0), (0, 2, 0)]);
    let q = gone(&g);
    assert_eq!(q.len(), 6, "edges x 2 sides x 2 halves = 4, the foot and the head: {:?}", q.iter().map(flat).collect::<Vec<_>>());
}

#[test]
fn a_repeater_between_stones_loses_its_sides() {
    let mut g = Grid::new();
    g.set(5, 5, 5, 93, 0);
    stone_around(&mut g, 5, 5, 5, &[(-1, 0, 0), (1, 0, 0), (0, 0, -1), (0, 0, 1)]);
    assert_eq!(gone(&g).len(), 4);
}

#[test]
fn what_vanilla_shows_stays() {
    // glass beside glass, a leaf beside a leaf, stone beside stone: vanilla's own rule, not this one's
    let mut g = Grid::new();
    g.set(5, 5, 5, 20, 0).set(6, 5, 5, 20, 0).set(5, 5, 6, 18, 0).set(6, 5, 6, 18, 0).set(5, 5, 7, 1, 0).set(6, 5, 7, 1, 0);
    assert!(gone(&g).is_empty());
    // a slab's rim on air, a stair's step above air
    let mut g = Grid::new();
    g.set(5, 5, 5, 44, 8).set(5, 5, 7, 53, 4);
    assert!(gone(&g).is_empty());
    // a block whose own wall is not on the cell's wall (a cactus-like inset: a fence post's sides) is kept
    let mut g = Grid::new();
    g.set(5, 5, 5, 85, 0);
    stone_around(&mut g, 5, 5, 5, &[(-1, 0, 0), (1, 0, 0), (0, 0, -1), (0, 0, 1)]);
    assert_eq!(gone(&g).len(), 8, "the rail ends (two rails, both ends, along x and along z); the post's sides are not on the wall");
}

#[test]
fn nothing_goes_while_every_face_is_forced() {
    let atlas = Atlas::test_atlas(8, 8, vec![Sprite::test_sprite("missingno", 0, 0, 4)]);
    let colors = Colormaps { grass: vec![0xFFFFFF; 65536], foliage: vec![0xFFFFFF; 65536] };
    let mut g = Grid::new();
    g.set(5, 5, 5, 1, 0).set(5, 6, 5, 44, 0);
    CULL_FACES_TEST.with(|c| c.set(Some(true)));
    let mut r = BlockRenderer::new(&g, &atlas, &colors, true, 2);
    CULL_FACES_TEST.with(|c| c.set(None));
    r.update_shape(44, 5, 6, 5);
    assert!(r.face_hidden(44, 0, 5, 5, 5));
    r.set_render_face_always(true);
    assert!(!r.face_hidden(44, 0, 5, 5, 5));
    r.set_render_face_always(false);
    r.set_forced_sprite(Some(atlas.sprite("missingno")));
    assert!(!r.face_hidden(44, 0, 5, 5, 5));
}
