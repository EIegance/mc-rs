//! WG-T2: node graphs for custom biome terrain. A classic shaping converted with `Graph::from_shaping` generates the very same chunks (bit for
//! bit), a free graph is deterministic and independent of the order chunks are made in, and a biome without a graph is untouched.

use mc_core::overworld::{OverworldGenerator, RawChunk};
use mc_worldgen_config::{
    BandBiome, BiomeColors, BiomeKind, BiomePlacement, BiomeShaping, Climate, Cliffs, CurveInput, CurvePoint, Easing, GenConfig, Graph, GraphDomain, GraphNode,
    HeightCurve, InteriorRise, NodeKind, NoiseTerm, SummitNoise, Terraces,
};
use std::sync::Arc;

#[path = "support/cpu_time.rs"]
mod cpu_time;
use cpu_time::cpu_ns;

const SEED: i64 = 20261031;
const ID: i32 = 41;
const WEIGHT: f64 = 8.0;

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
fn blocks(cfg: &GenConfig, from: (i32, i32), side: i32, reverse: bool) -> Vec<Vec<u8>> {
    let cfg = cfg.clone();
    big(move || {
        let mut g = OverworldGenerator::with_config(SEED, Arc::new(cfg));
        g.set_top(256);
        let mut coords: Vec<(i32, i32)> = (from.0..from.0 + side).flat_map(|x| (from.1..from.1 + side).map(move |z| (x, z))).collect();
        if reverse {
            coords.reverse();
        }
        let mut out: Vec<(i32, i32, RawChunk)> = coords.into_iter().map(|(x, z)| (x, z, g.generate(x, z))).collect();
        out.sort_by_key(|(x, z, _)| (*x, *z));
        out.into_iter().map(|(_, _, c)| c.blocks.to_vec()).collect()
    })
}

/// The chunk origin of a `side` x `side` chunk area that lies (nearly) wholly in the custom biome.
fn area(side: i32) -> (i32, i32) {
    big(move || {
        let cfg = config(Some(biome(None, None)));
        let mut src = mc_core::biome_source::BiomeSource::with_gen_config(SEED, &cfg);
        let (w, x0, z0) = (600, -300, -300);
        let ids = src.get_noise_biomes(x0, z0, w, w);
        let n = 4 * (side + 2);
        for cz in (0..w - n).step_by(4) {
            for cx in (0..w - n).step_by(4) {
                let mut hit = 0;
                for j in (0..n).step_by(2) {
                    for i in (0..n).step_by(2) {
                        hit += i32::from(ids[((cz + j) * w + cx + i) as usize] == ID);
                    }
                }
                if hit * 100 >= (n / 2) * (n / 2) * 90 {
                    return ((x0 + cx) / 4 + 1, (z0 + cz) / 4 + 1);
                }
            }
        }
        panic!("no area of the custom biome found")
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
    let on = |r: &mut Rng| all || r.chance(0.5);
    if on(r) {
        s.ridged = Some(NoiseTerm::new(r.f(40.0, 400.0), r.f(-30.0, 60.0), r.i(1, 5)));
    }
    if on(r) {
        s.billow = Some(NoiseTerm::new(r.f(40.0, 400.0), r.f(-20.0, 40.0), r.i(1, 4)));
    }
    if on(r) {
        let y = r.chance(0.3) && !all;
        s.height_curve = Some(if y {
            HeightCurve { input: CurveInput::Y, scale: 100.0, octaves: 1, points: vec![CurvePoint { at: 60.0, offset: 0.0 }, CurvePoint { at: r.f(95.0, 120.0), offset: r.f(2.0, 15.0) }], smooth: r.chance(0.4) }
        } else {
            HeightCurve {
                input: CurveInput::Noise,
                scale: r.f(60.0, 500.0),
                octaves: r.i(1, 4),
                points: vec![CurvePoint { at: -1.0, offset: r.f(-15.0, 0.0) }, CurvePoint { at: 0.0, offset: 0.0 }, CurvePoint { at: 1.0, offset: r.f(5.0, 50.0) }],
                smooth: r.chance(0.4),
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
    let at = area(5);
    let plain = blocks(&config(None), at, 5, false);
    let mut changed = 0;
    for (n, s) in cases.iter().enumerate() {
        let classic = checked(config(Some(biome(Some(s.clone()), None))));
        let (rest, g) = converted(s);
        assert_eq!(g.problems(GraphDomain::Terrain), vec![], "case {n}");
        let graphed = checked(config(Some(biome(rest, Some(g)))));
        let (a, b) = (blocks(&classic, at, 5, false), blocks(&graphed, at, 5, false));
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
        node(9, NodeKind::SlopeMask, &[("lo", 0.5), ("hi", 0.7), ("softness", 0.2)], &[("in", 6)]),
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
    let at = area(5);
    let a = blocks(&cfg, at, 5, false);
    let b = blocks(&cfg, at, 5, true);
    assert!(a == b, "chunk order changed the terrain");
    assert!(a != blocks(&config(None), at, 5, false), "the graph changed nothing");
}

/// A slope mask must not depend on the window the columns were made in (a chunk border is the edge of a window): two windows that overlap
/// agree on the columns they share.
#[test]
fn a_slope_mask_is_the_same_whichever_window_makes_it() {
    let cfg = checked(config(Some(biome(None, Some(free_graph())))));
    let preview = |x0: f64, z0: f64| mc_core::overworld::terrain_graph_preview(&cfg, SEED, ID, Some(9), x0, z0, 8, 8, 16.0).expect("the graph compiles");
    let (a, b) = (preview(0.0, 0.0), preview(64.0, 32.0));
    let mut shared = 0;
    let mut varied = false;
    for j in 2..8 {
        for i in 4..8 {
            let (va, vb) = (a[j * 8 + i], b[(j - 2) * 8 + (i - 4)]);
            assert_eq!(va, vb, "column ({i},{j}) of the first window");
            shared += 1;
            varied |= a.iter().any(|&x| x != va);
        }
    }
    assert_eq!(shared, 24);
    assert!(varied, "the slope mask is flat");
    // (the mask reads the biome height through a node that needs it: refused)
    let mut bad = free_graph();
    bad.nodes.iter_mut().find(|n| n.id == 9).unwrap().inputs.insert("in".into(), 8);
    assert!(!bad.problems(GraphDomain::Terrain).is_empty());
}

// ---------------------------------------------------------------------------------------------------------------------------------
// cost

/// A 20-node terrain graph: three noises (ridged, billow, plain), a mask, a terrace, a curve, mixes and sums.
fn twenty_node_graph() -> Graph {
    let mut g = Graph::new(vec![
        node(1, NodeKind::Noise, &[("shape", 1.0), ("scale", 160.0), ("octaves", 4.0), ("amplitude", 40.0)], &[]),
        node(2, NodeKind::Noise, &[("shape", 2.0), ("scale", 90.0), ("octaves", 3.0), ("amplitude", 15.0)], &[]),
        node(3, NodeKind::Noise, &[("shape", 0.0), ("scale", 300.0), ("octaves", 2.0), ("amplitude", 1.0)], &[]),
        node(4, NodeKind::Curve, &[], &[("in", 3)]),
        node(5, NodeKind::NoiseMask, &[("threshold", 0.1), ("softness", 0.5)], &[("in", 3)]),
        node(6, NodeKind::Mix, &[], &[("a", 2), ("b", 1), ("mask", 5)]),
        node(7, NodeKind::BiomeHeight, &[], &[]),
        node(8, NodeKind::Add, &[], &[("a", 6), ("b", 4)]),
        node(9, NodeKind::Terrace, &[("step", 6.0), ("smoothness", 0.3), ("world", 0.0)], &[("in", 8)]),
        node(10, NodeKind::BiomeRoughness, &[], &[]),
        node(11, NodeKind::Multiply, &[], &[("a", 10), ("b", 9)]),
        node(12, NodeKind::Constant, &[("value", 0.5)], &[]),
        node(13, NodeKind::Multiply, &[], &[("a", 11), ("b", 12)]),
        node(14, NodeKind::HeightMask, &[("lo", 0.0), ("hi", 40.0), ("falloff", 20.0)], &[("in", 13)]),
        node(15, NodeKind::Mix, &[], &[("a", 8), ("b", 13), ("mask", 14)]),
        node(16, NodeKind::Max, &[], &[("a", 15), ("b", 7)]),
        node(17, NodeKind::Subtract, &[], &[("a", 16), ("b", 7)]),
        node(18, NodeKind::Abs, &[], &[("in", 17)]),
        node(19, NodeKind::Add, &[], &[("a", 18), ("b", 9)]),
        node(20, NodeKind::OutGround, &[("mode", 0.0)], &[("height", 19)]),
    ]);
    g.nodes[3].curve = vec![CurvePoint { at: -1.0, offset: -10.0 }, CurvePoint { at: 0.3, offset: 5.0 }, CurvePoint { at: 1.0, offset: 40.0 }];
    g
}

/// The `Terrain` stage time per chunk (ms) of a config over a block of chunks, best of `reps`.
fn terrain_ms(cfg: &GenConfig, reps: usize) -> f64 {
    let cfg = cfg.clone();
    let at = area(8);
    big(move || {
        // the stage timers read this thread's CPU time (a loaded machine stretches wall time, not CPU time)
        mc_core::gen_timing::set_thread_cpu_clock(true);
        let mut best = f64::MAX;
        for _ in 0..reps {
            let mut g = OverworldGenerator::with_config(SEED, Arc::new(cfg.clone()));
            g.set_top(256);
            mc_core::gen_timing::set_enabled(true);
            mc_core::gen_timing::take();
            let mut n = 0;
            for cx in at.0..at.0 + 8 {
                for cz in at.1..at.1 + 8 {
                    std::hint::black_box(g.generate(cx, cz));
                    n += 1;
                }
            }
            mc_core::gen_timing::set_enabled(false);
            let t = mc_core::gen_timing::take();
            let i = mc_core::gen_timing::STAGES.iter().position(|&s| s == mc_core::gen_timing::Stage::Terrain).unwrap();
            best = best.min(t.nanos[i] as f64 / 1e6 / n as f64);
        }
        best
    })
}

#[test]
fn a_graph_costs_about_what_the_fields_cost_on_the_terrain_stage() {
    let mut r = Rng(7);
    let s = random_shaping(&mut r, true);
    let (rest, conv) = converted(&s);
    let (classic, graph, wide, plain) = (
        checked(config(Some(biome(Some(s.clone()), None)))),
        checked(config(Some(biome(rest.clone(), Some(conv))))),
        checked(config(Some(biome(rest, Some(twenty_node_graph()))))),
        checked(config(Some(biome(None, None)))),
    );
    let (a, b, c, p) = (terrain_ms(&classic, 5), terrain_ms(&graph, 5), terrain_ms(&wide, 5), terrain_ms(&plain, 5));
    let line = format!("terrain stage per chunk: plain {p:.3} ms, classic fields {a:.3} ms, converted graph {b:.3} ms ({:+.1} %), 20-node graph {c:.3} ms ({:+.1} % of classic)", (b / a - 1.0) * 100.0, (c / a - 1.0) * 100.0);
    eprintln!("{line}");
    // (WG_T2_SHOW=1 turns the numbers into a failure message, which the test runner prints)
    assert!(std::env::var("WG_T2_SHOW").is_err(), "{line}");
    assert!(b < a * 1.5 + 0.05, "converted graph {b} ms against {a} ms");
    assert!(c < a * 3.0 + 0.1, "20-node graph {c} ms against {a} ms");
}

#[test]
fn a_cave_graph_costs_about_what_the_recipe_costs() {
    use mc_core::deep_gen::DeepGenerator;
    use mc_worldgen_config::{Combine, DeepConfig, ExtraCarver, ExtraKind, NoiseLayer};
    let recipe = ExtraCarver::new(ExtraKind::Recipe, true);
    let converted = ExtraCarver { recipe: Vec::new(), graph: Some(Graph::from_layers(&recipe.recipe)), ..recipe.clone() };
    // a 4-noise cave graph: about 20 nodes (the cost is this thread's CPU time, `cpu_time`: best of 5)
    let mut layers = vec![NoiseLayer::blobs(24.0, 0.6), NoiseLayer::blobs(18.0, 0.9), NoiseLayer::blobs(40.0, 0.55), NoiseLayer::blobs(12.0, 0.8)];
    layers[1].ridge = true;
    layers[3].op = Combine::Max;
    let wide = ExtraCarver { recipe: Vec::new(), graph: Some(Graph::from_layers(&layers)), ..recipe.clone() };
    let time = |e: &ExtraCarver| {
        let mut d = DeepConfig::default();
        d.carvers.extra = vec![e.clone()];
        let g = DeepGenerator::new(SEED, &d, -128);
        let mut best = f64::MAX;
        for _ in 0..5 {
            let t = cpu_ns();
            let mut n = 0usize;
            for cx in -3..3 {
                for cz in -3..3 {
                    n += g.column(cx, cz).iter().filter(|&&b| b == 0).count();
                }
            }
            std::hint::black_box(n);
            best = best.min((cpu_ns() - t) / 1.0e6 / 36.0);
        }
        best
    };
    let (a, b, c) = (time(&recipe), time(&converted), time(&wide));
    let line = format!("deep column per chunk: recipe {a:.3} ms, converted graph {b:.3} ms ({:+.1} %), 4-noise graph {c:.3} ms", (b / a - 1.0) * 100.0);
    eprintln!("{line}");
    assert!(std::env::var("WG_T2_SHOW").is_err(), "{line}");
    assert!(b < a * 1.5 + 0.1, "converted graph {b} ms against {a} ms");
}
