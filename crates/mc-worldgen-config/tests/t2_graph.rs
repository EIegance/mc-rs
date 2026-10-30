//! WG-T2: node graphs in the config document: absent = the old text and hash, present = round-trip, validation, `ui` leaves the hash, packs.

use mc_worldgen_config::graph::{starter_caves, starter_terrain};
use mc_worldgen_config::pack::{read_pack, write_pack, PackMeta};
use mc_worldgen_config::*;

fn with_graphs() -> WorldgenConfig {
    let mut c = WorldgenConfig::vanilla();
    let mut a = BandBiome::frozen_peaks();
    a.name = "mesa".into();
    a.id = 40;
    a.decorator.biome = 40;
    a.base_height = Some(0.3);
    a.height_variation = Some(0.4);
    a.graph = Some(starter_terrain("mesa").unwrap());
    c.gen.band_biomes = vec![a];
    c.gen.layers.placements = vec![BiomePlacement { biome: 40, climate: Climate::Any, weight: 1.0 }];
    let mut e = ExtraCarver::new(ExtraKind::Recipe, false);
    e.recipe.clear();
    e.graph = Some(starter_caves());
    c.gen.carvers.extra = vec![e];
    c
}

#[test]
fn without_a_graph_the_document_and_the_hash_are_unchanged() {
    assert_eq!(WorldgenConfig::vanilla().content_hash(), "15e51225ee32624c");
    let c = with_graphs();
    assert!(c.hash_input().contains("\"graph\""));
    let mut plain = c.clone();
    plain.gen.band_biomes[0].graph = None;
    plain.gen.carvers.extra.clear();
    assert!(!plain.hash_input().contains("graph"));
    assert!(!plain.canonical_json().contains("graph"));
}

#[test]
fn node_positions_leave_the_hash_but_parameters_do_not() {
    let c = with_graphs();
    let mut moved = c.clone();
    for v in moved.gen.band_biomes[0].graph.as_mut().unwrap().ui.values_mut() {
        v[0] += 50;
    }
    moved.gen.carvers.extra[0].graph.as_mut().unwrap().ui.clear();
    assert_eq!(moved.content_hash(), c.content_hash());
    assert_ne!(moved.canonical_json(), c.canonical_json(), "the file keeps the positions");
    let mut edited = c.clone();
    edited.gen.band_biomes[0].graph.as_mut().unwrap().nodes[0].p.insert("scale".into(), 99.0);
    assert_ne!(edited.content_hash(), c.content_hash());
}

#[test]
fn a_graph_survives_the_file_and_a_pack() {
    let c = with_graphs();
    assert_eq!(c.validate(), Vec::<Issue>::new());
    let back = WorldgenConfig::load(&c.canonical_json()).unwrap();
    assert_eq!(back, c);
    assert_eq!(back.content_hash(), c.content_hash());
    let bytes = write_pack(&c, &PackMeta { name: "Graphs".into(), ..PackMeta::default() }, "test", None).unwrap();
    let pack = read_pack(&bytes).unwrap();
    assert_eq!(pack.config.gen.band_biomes[0].graph, c.gen.band_biomes[0].graph);
    assert_eq!(pack.config.gen.carvers.extra[0].graph, c.gen.carvers.extra[0].graph);
    assert_eq!(pack.config.content_hash(), c.content_hash());
}

fn paths(c: &WorldgenConfig) -> Vec<String> {
    c.validate().into_iter().map(|i| i.path).collect()
}

#[test]
fn a_bad_graph_is_named_by_the_validator() {
    let mut c = with_graphs();
    // a parameter out of range
    c.gen.band_biomes[0].graph.as_mut().unwrap().nodes[0].p.insert("octaves".into(), 9.0);
    assert_eq!(paths(&c), ["band_biomes[0].graph.nodes[0].p.octaves"]);
    // classic terms and a graph together
    let mut c = with_graphs();
    c.gen.band_biomes[0].shaping = Some(BiomeShaping { ridged: Some(NoiseTerm::new(100.0, 10.0, 2)), ..Default::default() });
    assert_eq!(paths(&c), ["band_biomes[0].graph"]);
    // ... but a blend radius may stay
    let mut c = with_graphs();
    c.gen.band_biomes[0].shaping = Some(BiomeShaping { blend_radius: Some(30), ..Default::default() });
    assert_eq!(paths(&c), Vec::<String>::new());
    // layers and a graph together; a graph on another kind
    let mut c = with_graphs();
    c.gen.carvers.extra[0].recipe = vec![NoiseLayer::blobs(20.0, 0.6)];
    assert_eq!(paths(&c), ["carvers.extra[0].graph"]);
    let mut c = with_graphs();
    c.gen.carvers.extra[0].kind = ExtraKind::Cheese;
    assert!(paths(&c).contains(&"carvers.extra[0].graph".to_string()));
    // a terrain node in a cave graph, a loop
    let mut c = with_graphs();
    let g = c.gen.carvers.extra[0].graph.as_mut().unwrap();
    g.nodes.push(GraphNode::new(99, NodeKind::BiomeHeight));
    assert!(paths(&c).iter().any(|p| p == "carvers.extra[0].graph.nodes[9]" || p.starts_with("carvers.extra[0].graph.nodes[")), "{:?}", paths(&c));
}

#[test]
fn a_converted_shaping_is_a_valid_graph_for_every_term() {
    let mut r = InteriorRise::new(10.0, 90.0, 40.0);
    r.summit = Some(SummitNoise { ridged: true, scale: 50.0, amplitude: 10.0, octaves: 2 });
    let s = BiomeShaping {
        ridged: Some(NoiseTerm::new(128.0, 30.0, 3)),
        billow: Some(NoiseTerm::new(64.0, 10.0, 2)),
        height_curve: Some(HeightCurve { input: CurveInput::Y, scale: 100.0, octaves: 1, points: vec![CurvePoint { at: 60.0, offset: 0.0 }, CurvePoint { at: 100.0, offset: 10.0 }], smooth: true }),
        terraces: Some(Terraces { step: 8.0, smoothness: 0.2 }),
        cliffs: Some(Cliffs { scale: 100.0, height: 10.0, threshold: 0.4, sharpness: 0.5 }),
        overhang: Some(0.5),
        peak_height: Some(120),
        interior_rise: Some(r),
        ..Default::default()
    };
    let g = Graph::from_shaping(&s);
    assert_eq!(g.problems(GraphDomain::Terrain), Vec::<(String, String)>::new());
    assert!(g.nodes.len() <= MAX_GRAPH_NODES);
    assert_eq!(g.interior_cap(), Some(90.0));
}
