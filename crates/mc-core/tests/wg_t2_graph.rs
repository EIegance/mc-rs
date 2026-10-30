//! WG-T2: node graphs for custom biome terrain. A classic shaping converted with `Graph::from_shaping` generates the very same chunks (bit for
//! bit), a free graph is deterministic and independent of the order chunks are made in, and a biome without a graph is untouched.

use mc_core::overworld::{OverworldGenerator, RawChunk};
use mc_worldgen_config::{
    BandBiome, BiomeColors, BiomeKind, BiomePlacement, BiomeShaping, Climate, Cliffs, CurveInput, CurvePoint, Easing, GenConfig, Graph, GraphDomain, GraphNode,
    HeightCurve, InteriorRise, NodeKind, NoiseTerm, SummitNoise, Terraces,
};
use std::sync::Arc;

const SEED: i64 = 20261031;
const ID: i32 = 41;
const WEIGHT: f64 = 3.0;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

fn biome(shaping: Option<BiomeShaping>, graph: Option<Graph>) -> BandBiome {
    let mut b = BandBiome::frozen_peaks();
    b.name = "hills_t2".into();
    b.id = ID;
    b.title = "hills t2".into();
    b.kind = BiomeKind::ExtremeHills;
    b.temperature = 0.4;
    b.rainfall = 0.5;
    b.snowy = false;
    b.rainy = true;
    b.top_block = 2;
    b.filler_block = 3;
    b.colors = BiomeColors::new(0x66AA66, 0x449944, 0x3F76E4, 0x78A7FF);
    b.decorator.biome = ID;
    b.decorator.kind = BiomeKind::ExtremeHills;
    b.base_height = Some(0.3);
    b.height_variation = Some(0.5);
    b.shaping = shaping;
    b.graph = graph;
    b
}

fn config(b: Option<BandBiome>) -> GenConfig {
    let mut c = GenConfig::default();
    c.terrain.max_height = 256;
    if let Some(b) = b {
        c.band_biomes.push(b);
        c.layers.placements.push(BiomePlacement { biome: ID, climate: Climate::Any, weight: WEIGHT });
    }
    c
}

fn checked(c: GenConfig) -> GenConfig {
    let issues = mc_worldgen_config::validate(&c);
    assert!(issues.is_empty(), "{issues:?}");
    c
}

/// The blocks of a square of chunks, in a fixed order or a shuffled one.
fn blocks(cfg: &GenConfig, from: i32, side: i32, reverse: bool) -> Vec<Vec<u8>> {
    let cfg = cfg.clone();
    big(move || {
        let mut g = OverworldGenerator::with_config(SEED, Arc::new(cfg));
        g.set_top(256);
        let mut coords: Vec<(i32, i32)> = (from..from + side).flat_map(|x| (from..from + side).map(move |z| (x, z))).collect();
        if reverse {
            coords.reverse();
        }
        let mut out: Vec<(i32, i32, RawChunk)> = coords.into_iter().map(|(x, z)| (x, z, g.generate(x, z))).collect();
        out.sort_by_key(|(x, z, _)| (*x, *z));
        out.into_iter().map(|(_, _, c)| c.blocks.to_vec()).collect()
    })
}

/// splitmix64 for the random configs.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn f(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * ((self.next() >> 40) as f32 / (1u64 << 24) as f32)
    }
    fn i(&mut self, lo: i32, hi: i32) -> i32 {
        lo + (self.next() % (hi - lo + 1) as u64) as i32
    }
    fn chance(&mut self, p: f32) -> bool {
        self.f(0.0, 1.0) < p
    }
}

fn random_shaping(r: &mut Rng, all: bool) -> BiomeShaping {
    let mut s = BiomeShaping::default();
    let mut on = |r: &mut Rng| all || r.chance(0.5);
    if on(r) {
        s.ridged = Some(NoiseTerm::new(r.f(40.0, 400.0), r.f(-30.0, 60.0), r.i(1, 5)));
    }
    if on(r) {
        s.billow = Some(NoiseTerm::new(r.f(40.0, 400.0), r.f(-20.0, 40.0), r.i(1, 4)));
    }
    if on(r) {
        let y = r.chance(0.3) && !all;
        s.height_curve = Some(if y {
            HeightCurve { input: CurveInput::Y, scale: 100.0, octaves: 1, points: vec![CurvePoint { at: 60.0, offset: 0.0 }, CurvePoint { at: r.f(95.0, 120.0), offset: r.f(2.0, 15.0) }] }
        } else {
            HeightCurve {
                input: CurveInput::Noise,
                scale: r.f(60.0, 500.0),
                octaves: r.i(1, 4),
                points: vec![CurvePoint { at: -1.0, offset: r.f(-15.0, 0.0) }, CurvePoint { at: 0.0, offset: 0.0 }, CurvePoint { at: 1.0, offset: r.f(5.0, 50.0) }],
            }
        });
    }
    if on(r) {
        s.terraces = Some(Terraces { step: r.f(3.0, 24.0), smoothness: r.f(0.0, 1.0) });
    }
    if on(r) {
        s.cliffs = Some(Cliffs { scale: r.f(60.0, 400.0), height: r.f(-30.0, 40.0), threshold: r.f(0.2, 0.8), sharpness: r.f(0.0, 1.0) });
    }
    if on(r) {
        s.overhang = Some(r.f(0.0, 1.5));
    }
    if on(r) {
        s.peak_height = Some(r.i(110, 200));
    }
    if on(r) {
        let mut rise = InteriorRise::new(r.f(0.0, 30.0), 0.0, r.f(-20.0, 90.0));
        rise.full = rise.start + r.f(8.0, 120.0);
        rise.easing = Easing::ALL[r.i(0, 5) as usize];
        if r.chance(0.3) {
            rise.sharpness = Some(r.f(0.0, 1.0));
        }
        if r.chance(0.5) {
            rise.summit = Some(SummitNoise { ridged: r.chance(0.5), scale: r.f(30.0, 200.0), amplitude: r.f(-20.0, 30.0), octaves: r.i(1, 4) });
        }
        if all {
            rise.easing = Easing::Custom;
            rise.curve = vec![CurvePoint { at: 0.0, offset: 0.0 }, CurvePoint { at: 0.5, offset: 0.2 }, CurvePoint { at: 1.0, offset: 1.0 }];
        }
        s.interior_rise = Some(rise);
    }
    if r.chance(0.3) {
        s.blend_radius = Some(r.i(10, 40));
    }
    s
}

fn converted(s: &BiomeShaping) -> (Option<BiomeShaping>, Graph) {
    let g = Graph::from_shaping(s);
    let rest = s.blend_radius.map(|b| BiomeShaping { blend_radius: Some(b), ..Default::default() });
    (rest, g)
}

#[test]
fn a_converted_shaping_generates_the_same_chunks() {
    let mut r = Rng(7);
    let mut cases: Vec<BiomeShaping> = vec![random_shaping(&mut r, true)];
    for _ in 0..5 {
        cases.push(random_shaping(&mut r, false));
    }
    let plain = blocks(&config(None), -4, 6, false);
    let mut changed = 0;
    for (n, s) in cases.iter().enumerate() {
        let classic = checked(config(Some(biome(Some(s.clone()), None))));
        let (rest, g) = converted(s);
        assert_eq!(g.problems(GraphDomain::Terrain), vec![], "case {n}");
        let graphed = checked(config(Some(biome(rest, Some(g)))));
        let (a, b) = (blocks(&classic, -4, 6, false), blocks(&graphed, -4, 6, false));
        for (i, (x, y)) in a.iter().zip(&b).enumerate() {
            assert!(x == y, "case {n} {s:?}: chunk {i} differs after the conversion");
        }
        changed += usize::from(a != plain);
    }
    assert!(changed >= 4, "the random shapings should change the terrain ({changed} of {})", cases.len());
}

fn node(id: u16, kind: NodeKind, p: &[(&str, f64)], inputs: &[(&str, u16)]) -> GraphNode {
    let mut n = GraphNode::new(id, kind);
    n.p = p.iter().map(|(k, v)| (k.to_string(), *v)).collect();
    n.inputs = inputs.iter().map(|(k, v)| (k.to_string(), *v)).collect();
    n
}

/// A graph that is not a conversion of anything: noise masks a ridged noise, mixed with a terraced one, over the biome height.
fn free_graph() -> Graph {
    Graph::new(vec![
        node(1, NodeKind::Noise, &[("shape", 1.0), ("scale", 180.0), ("octaves", 4.0), ("amplitude", 60.0)], &[]),
        node(2, NodeKind::Noise, &[("shape", 0.0), ("scale", 400.0), ("octaves", 2.0), ("amplitude", 1.0)], &[]),
        node(3, NodeKind::NoiseMask, &[("threshold", 0.0), ("softness", 0.4)], &[("in", 2)]),
        node(4, NodeKind::Noise, &[("shape", 2.0), ("scale", 90.0), ("octaves", 3.0), ("amplitude", 14.0)], &[]),
        node(5, NodeKind::Terrace, &[("step", 6.0), ("smoothness", 0.3), ("world", 0.0)], &[("in", 4)]),
        node(6, NodeKind::Mix, &[], &[("a", 5), ("b", 1), ("mask", 3)]),
        node(7, NodeKind::BiomeHeight, &[], &[]),
        node(8, NodeKind::Add, &[], &[("a", 7), ("b", 6)]),
        node(9, NodeKind::SlopeMask, &[("lo", 0.1), ("hi", 3.0), ("softness", 0.3)], &[("in", 8)]),
        node(10, NodeKind::Multiply, &[], &[("a", 9), ("b", 4)]),
        node(11, NodeKind::Add, &[], &[("a", 8), ("b", 10)]),
        node(12, NodeKind::OutGround, &[("mode", 1.0)], &[("height", 11)]),
    ])
}

#[test]
fn a_free_graph_shapes_terrain_deterministically_in_any_order() {
    let g = free_graph();
    assert_eq!(g.problems(GraphDomain::Terrain), vec![]);
    let cfg = checked(config(Some(biome(None, Some(g)))));
    let a = blocks(&cfg, -3, 5, false);
    let b = blocks(&cfg, -3, 5, true);
    assert!(a == b, "chunk order changed the terrain");
    assert!(a != blocks(&config(None), -3, 5, false), "the graph changed nothing");
}

#[test]
fn a_config_without_a_graph_serialises_without_the_key() {
    let c = config(Some(biome(None, None)));
    assert!(!serde_json::to_string(&c).unwrap().contains("\"graph\""));
    let with = config(Some(biome(None, Some(free_graph()))));
    let json = serde_json::to_string(&with).unwrap();
    assert!(json.contains("\"graph\""));
    let back: GenConfig = serde_json::from_str(&json).unwrap();
    assert_eq!(back, with);
}
