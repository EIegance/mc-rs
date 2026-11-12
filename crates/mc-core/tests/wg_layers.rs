//! WG-LAYERS: a layer stack compiles to the node graph, so a converted shaping / graph / cave recipe generates the very same chunks (bit for
//! bit), a hidden layer is skipped, and a free stack is deterministic and independent of the order chunks are made in.

use mc_core::overworld::{OverworldGenerator, RawChunk};
use mc_worldgen_config::{
    layers_from_graph, layers_from_shaping, BandBiome, BiomeColors, BiomeKind, BiomePlacement, BiomeShaping, CaveMask, Climate, Cliffs, Combine, CurveInput, CurvePoint, CurveSource,
    Easing, ExtraCarver, ExtraKind, GenConfig, Graph, HeightCurve, InteriorRise, LayerBlend, LayerKind, LayerMask, NoiseLayer, NoiseShape, NoiseTerm, SummitNoise, TerrainLayer, Terraces, YFade,
};
use std::sync::Arc;

const SEED: i64 = 20261101;
const ID: i32 = 41;
const WEIGHT: f64 = 8.0;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

fn biome() -> BandBiome {
    let mut b = BandBiome::frozen_peaks();
    b.name = "hills_layers".into();
    b.id = ID;
    b.title = "hills layers".into();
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
        let cfg = config(Some(biome()));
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

fn rest_of(s: &BiomeShaping) -> Option<BiomeShaping> {
    s.blend_radius.map(|b| BiomeShaping { blend_radius: Some(b), ..Default::default() })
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
        let mut classic = biome();
        classic.shaping = Some(s.clone());
        let classic = checked(config(Some(classic)));
        // (the converter of the document: layers, and the blend radius stays on the biome)
        let mut layered = biome();
        layered.shaping = Some(s.clone());
        assert!(layered.convert_to_layers() || !s.has_terms());
        assert_eq!(layered.layers, layers_from_shaping(s));
        assert_eq!(layered.shaping, rest_of(s), "case {n}");
        let layered = checked(config(Some(layered)));
        let (a, b) = (blocks(&classic, at, 5, false), blocks(&layered, at, 5, false));
        for (i, (x, y)) in a.iter().zip(&b).enumerate() {
            assert!(x == y, "case {n} {s:?}: chunk {i} differs after the conversion");
        }
        changed += usize::from(a != plain);
    }
    assert!(changed >= 4, "the random shapings should change the terrain ({changed} of {})", cases.len());
}

#[test]
fn a_converted_graph_generates_the_same_chunks() {
    let mut r = Rng(9);
    let at = area(5);
    let plain = blocks(&config(None), at, 5, false);
    let mut graphs: Vec<Graph> = vec![Graph::from_shaping(&random_shaping(&mut r, true)), Graph::from_shaping(&random_shaping(&mut r, false))];
    graphs.push(mc_worldgen_config::graph::starter_terrain("mountains").unwrap());
    graphs.push(mc_worldgen_config::graph::starter_terrain("mesa").unwrap());
    graphs.push(mc_worldgen_config::graph::starter_terrain("islands").unwrap());
    let mut legacy = 0;
    for (n, g) in graphs.into_iter().enumerate() {
        let mut gb = biome();
        gb.graph = Some(g.clone());
        let graphed = checked(config(Some(gb)));
        let mut lb = biome();
        lb.layers = layers_from_graph(&g);
        legacy += usize::from(matches!(lb.layers[..], [TerrainLayer { kind: LayerKind::LegacyGraph { .. }, .. }]));
        let layered = checked(config(Some(lb)));
        let (a, b) = (blocks(&graphed, at, 5, false), blocks(&layered, at, 5, false));
        for (i, (x, y)) in a.iter().zip(&b).enumerate() {
            assert!(x == y, "graph {n}: chunk {i} differs after the conversion");
        }
        assert!(a != plain, "graph {n} changed nothing");
    }
    assert_eq!(legacy, 2, "the island mix and the plain-value terrace of the mesa stay legacy layers");
}

fn noise(shape: NoiseShape, scale: f32, octaves: i32, amplitude: f32) -> TerrainLayer {
    TerrainLayer::new(LayerKind::Noise { shape, scale, octaves, amplitude, warp: 0.0 })
}

/// A stack of its own: masks, blends, a modifier, a legacy-free mix.
fn free_stack() -> Vec<TerrainLayer> {
    let mut crags = noise(NoiseShape::Ridged, 160.0, 4, 50.0).with_salt(21);
    crags.masks = vec![LayerMask::Noise { scale: 300.0, octaves: 2, threshold: 0.0, fade: 0.4, salt: Some(22) }];
    let mut knolls = noise(NoiseShape::Billow, 80.0, 3, 14.0).with_salt(23);
    knolls.blend = LayerBlend::Max;
    knolls.strength = 0.7;
    knolls.masks = vec![LayerMask::Height { min: 70.0, max: 150.0, fade: 20.0 }];
    knolls.invert = true;
    let tiers = TerrainLayer::new(LayerKind::Terraces(Terraces { step: 7.0, smoothness: 0.3 }));
    let curve = TerrainLayer::new(LayerKind::Curve { input: CurveSource::HeightSoFar, points: vec![CurvePoint { at: 0.0, offset: 0.0 }, CurvePoint { at: 60.0, offset: 40.0 }], smooth: true });
    vec![crags, knolls, curve, tiers]
}

#[test]
fn a_free_stack_is_deterministic_in_any_order_and_a_hidden_layer_is_skipped() {
    let at = area(5);
    let plain = blocks(&config(None), at, 5, false);
    let mut b = biome();
    b.layers = free_stack();
    let cfg = checked(config(Some(b.clone())));
    let (fwd, rev) = (blocks(&cfg, at, 5, false), blocks(&cfg, at, 5, true));
    assert!(fwd == rev, "chunk order changed the terrain");
    assert!(fwd != plain, "the stack changed nothing");
    // a hidden layer is as good as absent (a hidden noise above does not move the seed variants of the layers below)
    let mut with_hidden = b.clone();
    with_hidden.layers.insert(0, noise(NoiseShape::Plain, 100.0, 2, 80.0).with_salt(99));
    with_hidden.layers[0].visible = false;
    // (the layers after it moved down one slot: their auto salts would move, so every layer of the free stack names its salt: the masks do too)
    let hidden_cfg = checked(config(Some(with_hidden)));
    assert!(blocks(&hidden_cfg, at, 5, false) == fwd, "a hidden layer changed the terrain");
    // an all-hidden stack is no stack
    let mut all = b.clone();
    all.layers.iter_mut().for_each(|l| l.visible = false);
    assert!(blocks(&checked(config(Some(all))), at, 5, false) == blocks(&checked(config(Some(biome()))), at, 5, false));
    // showing the hidden layer changes it
    let mut shown = b;
    shown.layers.insert(0, noise(NoiseShape::Plain, 100.0, 2, 80.0).with_salt(99));
    assert!(blocks(&checked(config(Some(shown))), at, 5, false) != fwd);
}

#[test]
fn a_mask_window_is_the_same_whichever_chunk_makes_it() {
    // (a slope mask reads the next columns: two windows that overlap agree on the columns they share, through the layers' compiled graph)
    let mut b = biome();
    let mut l = noise(NoiseShape::Billow, 90.0, 2, 12.0).with_salt(31);
    l.masks = vec![LayerMask::Slope { min: 0.05, max: 0.6, fade: 0.1 }];
    b.layers = vec![noise(NoiseShape::Plain, 140.0, 3, 40.0).with_salt(30), l];
    let cfg = checked(config(Some(b)));
    let preview = |x0: f64, z0: f64| mc_core::overworld::terrain_graph_preview(&cfg, SEED, ID, None, x0, z0, 8, 8, 16.0).expect("the stack compiles");
    let (a, c) = (preview(0.0, 0.0), preview(64.0, 32.0));
    let mut varied = false;
    for j in 2..8 {
        for i in 4..8 {
            let (va, vc) = (a[j * 8 + i], c[(j - 2) * 8 + (i - 4)]);
            assert_eq!(va, vc, "column ({i},{j}) of the first window");
            varied |= a.iter().any(|&x| x != va);
        }
    }
    assert!(varied, "the stack is flat");
}

/// WG-PRESETS-C: a noise layer's domain warp. Warp 0 is the node the layer always compiled to (no parameter, the same chunks); a warp changes
/// the chunks, is deterministic in any chunk order, and the warped columns agree between two windows (a pure function of the position).
#[test]
fn a_warped_noise_is_a_different_pure_noise_and_warp_zero_is_the_old_node() {
    use mc_worldgen_config::compile_terrain;
    let plain = noise(NoiseShape::Ridged, 160.0, 4, 50.0).with_salt(21);
    let mut warped = plain.clone();
    warped.kind = LayerKind::Noise { shape: NoiseShape::Ridged, scale: 160.0, octaves: 4, amplitude: 50.0, warp: 40.0 };
    let (gp, gw) = (compile_terrain(std::slice::from_ref(&plain)).unwrap().graph, compile_terrain(std::slice::from_ref(&warped)).unwrap().graph);
    let node = |g: &Graph| g.nodes.iter().find(|n| n.kind == mc_worldgen_config::NodeKind::Noise).unwrap().clone();
    assert!(node(&gp).opt("warp").is_none(), "warp 0 adds no parameter");
    assert_eq!(node(&gw).opt("warp"), Some(40.0));
    assert_ne!(gp.semantic_key(), gw.semantic_key());
    // the chunks
    let at = area(5);
    let mut b = biome();
    b.layers = vec![plain];
    let before = blocks(&checked(config(Some(b.clone()))), at, 5, false);
    b.layers = vec![warped];
    let cfg = checked(config(Some(b)));
    let (fwd, rev) = (blocks(&cfg, at, 5, false), blocks(&cfg, at, 5, true));
    assert!(fwd == rev, "chunk order changed the warped terrain");
    assert!(fwd != before, "the warp changed nothing");
    let preview = |x0: f64, z0: f64| mc_core::overworld::terrain_graph_preview(&cfg, SEED, ID, None, x0, z0, 8, 8, 16.0).expect("the stack compiles");
    let (a, c) = (preview(0.0, 0.0), preview(64.0, 32.0));
    for j in 2..8 {
        for i in 4..8 {
            assert_eq!(a[j * 8 + i], c[(j - 2) * 8 + (i - 4)], "column ({i},{j}) of the first window");
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------------------------
// caves

fn cave_blocks(e: &ExtraCarver, chunks: &[(i32, i32)]) -> Vec<Vec<u8>> {
    let mut cfg = GenConfig::default();
    cfg.carvers.extra = vec![e.clone()];
    let cfg = Arc::new(cfg);
    let chunks = chunks.to_vec();
    big(move || {
        let mut g = OverworldGenerator::with_config(SEED, cfg);
        chunks.iter().map(|&(x, z)| g.generate(x, z).blocks.to_vec()).collect()
    })
}

fn recipe_carver(layers: Vec<NoiseLayer>) -> ExtraCarver {
    ExtraCarver { recipe: layers, enabled: true, min_y: 6, max_y: 80, ..ExtraCarver::new(ExtraKind::Recipe, true) }
}

#[test]
fn a_converted_cave_recipe_carves_the_same_cells_and_a_hidden_cave_layer_is_skipped() {
    let mut a = NoiseLayer::blobs(24.0, 0.55);
    a.warp = 5.0;
    let mut b = NoiseLayer::blobs(18.0, 0.8);
    b.ridge = true;
    b.op = Combine::Max;
    b.fade_in = Some(YFade { from: 8, to: 24 });
    let mut c = NoiseLayer::blobs(10.0, 0.7);
    c.op = Combine::Subtract;
    c.octaves = 1;
    let chunks = [(0, 0), (-3, 2), (5, 5)];
    let mut carved = 0usize;
    for recipe in [vec![a.clone()], vec![a.clone(), b.clone()], vec![a.clone(), b.clone(), c.clone()]] {
        let classic = recipe_carver(recipe.clone());
        let mut layered = recipe_carver(recipe);
        assert!(layered.to_cave_layers());
        let (x, y) = (cave_blocks(&classic, &chunks), cave_blocks(&layered, &chunks));
        assert!(x == y, "a converted recipe carves other cells");
        let off = ExtraCarver { enabled: false, ..classic.clone() };
        assert!(x != cave_blocks(&off, &chunks), "the recipe carved nothing");
        carved += x.iter().map(|b| b.iter().filter(|&&v| v == 0).count()).sum::<usize>();
        // (and the same through the recipe's graph form)
        let mut via_graph = recipe_carver(classic.recipe.clone());
        via_graph.graph = Some(Graph::from_layers(&classic.recipe));
        via_graph.recipe.clear();
        assert!(via_graph.to_cave_layers() && via_graph.cave_layers.len() == classic.recipe.len());
        assert!(cave_blocks(&via_graph, &chunks) == x);
    }
    assert!(carved > 1000, "the recipes should carve something ({carved})");
    // hiding the middle layer = a recipe without it, with the seeds of the layers after it kept (salt = the original index)
    let mut stack = recipe_carver(vec![a.clone(), b, c.clone()]);
    stack.to_cave_layers();
    stack.cave_layers[1].visible = false;
    let mut two = recipe_carver(vec![a, c]);
    two.to_cave_layers();
    two.cave_layers[1].salt = Some(2);
    assert!(cave_blocks(&stack, &chunks) == cave_blocks(&two, &chunks), "a hidden cave layer is not skipped");
    // a mask changes the cells, deterministically
    let mut masked = two.clone();
    masked.cave_layers[0].masks = vec![CaveMask::Height { min: 20.0, max: 50.0, fade: 8.0 }];
    let (m1, m2) = (cave_blocks(&masked, &chunks), cave_blocks(&masked, &chunks));
    assert!(m1 == m2 && m1 != cave_blocks(&two, &chunks));
}
