//! Tests of the cave node graphs (WG-T2): a converted recipe carves the same cells, the cell bounds of random graphs are sound, slices agree.

use super::graph::{graph_slice, run_graph_grid, CaveGraph};
use super::{Rule, Sink};
use crate::biome::block;
use crate::gen_config::{CarverConfig, Combine, ExtraCarver, ExtraKind, Graph, GraphNode, NodeKind, NoiseLayer, YFade};
use mc_worldgen_config::{CurvePoint, GraphDomain};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn f(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * ((self.next() >> 11) as f64 / (1u64 << 53) as f64)
    }
    fn i(&mut self, lo: i32, hi: i32) -> i32 {
        lo + (self.next() % (hi - lo + 1) as u64) as i32
    }
    fn chance(&mut self, p: f64) -> bool {
        self.f(0.0, 1.0) < p
    }
}

fn carve(e: &ExtraCarver, chunk: (i32, i32), skip: bool) -> Vec<u8> {
    let mut blocks = vec![block::STONE; 256 * 128];
    if skip {
        let k = CarverConfig { extra: vec![e.clone()], ..CarverConfig::default() };
        super::carve_extras(777, &k, chunk, &mut blocks, None, &|_, _| block::GRASS);
    } else {
        // (the same carver with the cell skipping off: the intervals may never hide a carved cell)
        let mut sink = Sink {
            blocks: &mut blocks,
            col_h: 128,
            base_x: chunk.0 * 16,
            base_z: chunk.1 * 16,
            biomes: None,
            surface_at: &|_, _| block::GRASS,
            carved: vec![Vec::new(); 1],
            tags: None,
            foreign: false,
            masks: Vec::new(),
            anchors: &[],
            hold: Vec::new(),
        };
        let rule = Rule::of(e, 0);
        let prog = CaveGraph::new(e.graph.as_ref().unwrap(), None).unwrap();
        run_graph_grid(777, 0, e, &prog, &mut sink, &mut |s, x, z, row| s.carve(&rule, x, z, row), false);
    }
    blocks
}

fn recipe(layers: Vec<NoiseLayer>) -> ExtraCarver {
    ExtraCarver { recipe: layers, ..ExtraCarver::new(ExtraKind::Recipe, false) }
}

fn graph_of(layers: &[NoiseLayer]) -> ExtraCarver {
    let g = Graph::from_layers(layers);
    assert_eq!(g.problems(GraphDomain::Cave), vec![]);
    ExtraCarver { recipe: Vec::new(), graph: Some(g), ..ExtraCarver::new(ExtraKind::Recipe, false) }
}

fn random_layers(r: &mut Rng) -> Vec<NoiseLayer> {
    (0..r.i(1, 5))
        .map(|_| {
            let mut l = NoiseLayer::blobs(r.f(8.0, 60.0), r.f(0.3, 0.9));
            l.scale = [r.f(6.0, 90.0), r.f(6.0, 90.0), r.f(6.0, 90.0)];
            l.octaves = r.i(1, 3);
            l.gain = r.f(0.5, 8.0);
            l.ridge = r.chance(0.4);
            l.warp = if r.chance(0.3) { r.f(2.0, 12.0) } else { 0.0 };
            l.op = [Combine::Add, Combine::Min, Combine::Max, Combine::Subtract][r.i(0, 3) as usize];
            if r.chance(0.4) {
                let a = r.i(6, 30);
                l.fade_in = Some(YFade { from: a, to: a + r.i(2, 20) });
            }
            if r.chance(0.4) {
                let a = r.i(30, 80);
                l.fade_out = Some(YFade { from: a, to: a + r.i(2, 20) });
            }
            l
        })
        .collect()
}

#[test]
fn a_converted_recipe_carves_the_same_cells() {
    let mut r = Rng(11);
    let mut sets: Vec<Vec<NoiseLayer>> = (0..8).map(|_| random_layers(&mut r)).collect();
    for kind in [ExtraKind::Cheese, ExtraKind::Noodles, ExtraKind::Sheets, ExtraKind::FluidZone, ExtraKind::Recipe] {
        sets.push(ExtraCarver::new(kind, false).compiled_layers());
    }
    let mut carved = 0;
    for layers in sets {
        let (a, b) = (recipe(layers.clone()), graph_of(&layers));
        for chunk in [(0, 0), (-3, 2), (5, 5)] {
            let (x, y) = (carve(&a, chunk, true), carve(&b, chunk, true));
            assert!(x == y, "chunk {chunk:?} of {layers:?}");
            carved += x.iter().filter(|&&v| v == block::AIR).count();
        }
    }
    assert!(carved > 1000, "the recipes should carve something ({carved})");
}

fn add(g: &mut Graph, kind: NodeKind, p: &[(&str, f64)], inputs: &[(&str, u16)]) -> u16 {
    let id = g.next_id();
    let mut n = GraphNode::new(id, kind);
    n.p = p.iter().map(|(k, v)| (k.to_string(), *v)).collect();
    n.inputs = inputs.iter().map(|(k, v)| (k.to_string(), *v)).collect();
    g.nodes.push(n);
    id
}

/// A random cave graph: noise nodes joined by random operations.
fn random_graph(r: &mut Rng) -> Graph {
    let mut g = Graph::new(Vec::new());
    let mut pool: Vec<u16> = Vec::new();
    for _ in 0..r.i(1, 3) {
        let p = [("scale_x", r.f(8.0, 70.0)), ("scale_y", r.f(8.0, 70.0)), ("scale_z", r.f(8.0, 70.0)), ("octaves", r.i(1, 3) as f64), ("warp", if r.chance(0.3) { 5.0 } else { 0.0 })];
        pool.push(add(&mut g, NodeKind::Noise3, &p, &[]));
    }
    pool.push(add(&mut g, NodeKind::Position, &[("axis", 1.0)], &[]));
    pool.push(add(&mut g, NodeKind::FadeY, &[("in_from", 8.0), ("in_to", 24.0)], &[]));
    let c = r.f(-1.0, 1.0);
    pool.push(add(&mut g, NodeKind::Constant, &[("value", c)], &[]));
    for _ in 0..r.i(4, 14) {
        let a = pool[r.i(0, pool.len() as i32 - 1) as usize];
        let b = pool[r.i(0, pool.len() as i32 - 1) as usize];
        let c = pool[r.i(0, pool.len() as i32 - 1) as usize];
        let id = match r.i(0, 12) {
            0 => add(&mut g, NodeKind::Add, &[], &[("a", a), ("b", b)]),
            1 => add(&mut g, NodeKind::Subtract, &[], &[("a", a), ("b", b)]),
            2 => add(&mut g, NodeKind::Multiply, &[], &[("a", a), ("b", b)]),
            3 => add(&mut g, NodeKind::Min, &[], &[("a", a), ("b", b)]),
            4 => add(&mut g, NodeKind::Max, &[], &[("a", a), ("b", b)]),
            5 => add(&mut g, NodeKind::Mix, &[], &[("a", a), ("b", b), ("mask", c)]),
            6 => add(&mut g, NodeKind::Ridge, &[], &[("in", a)]),
            7 => add(&mut g, NodeKind::Abs, &[], &[("in", a)]),
            8 => {
                let p = [("in_lo", r.f(-1.0, 0.0)), ("in_hi", r.f(0.5, 2.0)), ("out_lo", r.f(-1.0, 0.0)), ("out_hi", r.f(0.0, 2.0)), ("clamp", r.i(0, 1) as f64)];
                add(&mut g, NodeKind::Remap, &p, &[("in", a)])
            }
            9 => {
                let p = [("lo", r.f(0.0, 0.5)), ("hi", r.f(0.5, 1.0)), ("falloff", r.f(0.0, 0.5))];
                add(&mut g, NodeKind::HeightMask, &p, &[("in", a)])
            }
            10 => {
                let p = [("threshold", r.f(0.0, 1.0)), ("softness", r.f(0.05, 0.6))];
                add(&mut g, NodeKind::NoiseMask, &p, &[("in", a)])
            }
            11 => {
                let id = add(&mut g, NodeKind::Curve, &[], &[("in", a)]);
                g.nodes.last_mut().unwrap().curve = vec![CurvePoint { at: 0.0, offset: -0.5 }, CurvePoint { at: 0.5, offset: 0.4 }, CurvePoint { at: 1.0, offset: 0.1 }];
                id
            }
            _ => add(&mut g, NodeKind::Add, &[], &[("a", a), ("b", c)]),
        };
        pool.push(id);
    }
    let last = *pool.last().unwrap();
    add(&mut g, NodeKind::OutAir, &[], &[("field", last)]);
    g
}

#[test]
fn the_cell_bounds_of_random_graphs_never_hide_a_carved_cell() {
    let mut r = Rng(5);
    let mut carved = 0;
    for n in 0..24 {
        let g = random_graph(&mut r);
        assert_eq!(g.problems(GraphDomain::Cave), vec![], "graph {n}");
        let e = ExtraCarver { recipe: Vec::new(), graph: Some(g), ..ExtraCarver::new(ExtraKind::Recipe, false) };
        for chunk in [(0, 0), (2, -1)] {
            let (skipped, full) = (carve(&e, chunk, true), carve(&e, chunk, false));
            assert!(skipped == full, "graph {n} chunk {chunk:?}: a skipped cell was carved by the full run");
            carved += full.iter().filter(|&&v| v == block::AIR).count();
        }
    }
    assert!(carved > 0, "no random graph carved anything");
}

#[test]
fn a_slice_of_a_converted_recipe_is_the_recipes_field() {
    let layers = random_layers(&mut Rng(3));
    let (a, b) = (recipe(layers.clone()), graph_of(&layers));
    let (origin, du, dv) = ([5.0, 30.0, -7.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
    let x = super::fields::slice(9, 0, &a, origin, du, dv, 12, 10);
    let y = super::fields::slice(9, 0, &b, origin, du, dv, 12, 10);
    assert_eq!(x.len(), 120);
    assert!(x == y);
    // a node's own values: the first noise node is a 0..1 noise
    let g = b.graph.as_ref().unwrap();
    let v = graph_slice(9, 0, g, Some(g.nodes[0].id), origin, du, dv, 12, 10, (8, 60));
    assert!(v.iter().all(|&n| (0.0..=1.0).contains(&n)), "{v:?}");
}
