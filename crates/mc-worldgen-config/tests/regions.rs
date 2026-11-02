//! Regions, shore variants and river handling (WG-REGION): hash neutrality while unused, the file format, validation through the document, the
//! ocean-distance and region masks compiling to graph nodes.

use mc_worldgen_config::*;

#[test]
fn a_config_without_regions_hashes_and_writes_as_before() {
    let v = WorldgenConfig::vanilla();
    assert_eq!(v.content_hash(), "15e51225ee32624c");
    let text = v.canonical_json();
    for key in ["regions", "shore_variants", "biome_rivers"] {
        assert!(!text.contains(key), "{key}");
    }
    for id in preset_ids() {
        let t = preset(id).unwrap().canonical_json();
        assert!(!t.contains("\"regions\"") && !t.contains("shore_variants") && !t.contains("biome_rivers"), "{id}");
    }
    // empty lists in a file are the same config
    let mut e = v.clone();
    e.gen.layers.regions = Vec::new();
    assert_eq!(e.content_hash(), v.content_hash());
}

fn ring_region() -> RegionDef {
    let mut d = RegionDef::new("Hills", RegionInterior::Rings { rings: vec![RingBand { biome: 3, from: 0.0, to: 1.0 }], wobble: 0.0 });
    d.rivers = RiverMode::Valley;
    d
}

#[test]
fn regions_round_trip_validate_and_change_the_hash() {
    let mut c = WorldgenConfig::vanilla();
    c.gen.layers.regions = vec![ring_region()];
    c.gen.layers.shore_variants = vec![ShoreVariant { parents: vec![1], ..ShoreVariant::new(22, [16.0, 48.0]) }];
    c.gen.layers.biome_rivers = vec![BiomeRivers { biome: 3, rivers: RiverMode::Avoid, width: None, depth: None }];
    assert!(c.validate().is_empty(), "{:?}", c.validate());
    assert_ne!(c.content_hash(), WorldgenConfig::vanilla().content_hash());
    let back = WorldgenConfig::from_json_str(&c.canonical_json()).unwrap();
    assert_eq!(back, c);
    assert_eq!(back.content_hash(), c.content_hash());
    // the default river mode is not written
    let json = serde_json::to_value(&c.gen.layers.regions[0]).unwrap();
    assert_eq!(json["rivers"], "valley");
    let mut plain = ring_region();
    plain.rivers = RiverMode::Normal;
    assert!(serde_json::to_value(&plain).unwrap().get("rivers").is_none());
}

#[test]
fn bad_regions_are_named_through_the_document_validator() {
    let mut c = WorldgenConfig::vanilla();
    let mut r = ring_region();
    r.spacing = 9000;
    r.radius = [800.0, 6000.0];
    c.gen.layers.regions = vec![r];
    c.gen.layers.biome_rivers = vec![BiomeRivers { biome: 7, rivers: RiverMode::Avoid, width: None, depth: None }];
    let paths: Vec<String> = c.validate().iter().map(|i| i.path.clone()).collect();
    assert!(paths.contains(&"layers.regions[0].spacing".to_string()), "{paths:?}");
    assert!(paths.contains(&"layers.biome_rivers[0].biome".to_string()), "{paths:?}");
}

#[test]
fn ocean_distance_and_region_masks_compile_to_graph_nodes_and_report_their_needs() {
    let mut layer = TerrainLayer::new(LayerKind::Noise { shape: NoiseShape::Plain, scale: 128.0, octaves: 2, amplitude: 20.0 });
    layer.masks = vec![LayerMask::OceanDistance { min: 0.0, max: 64.0, fade: 16.0 }, LayerMask::Region { field: "2:inside".into(), min: 0.2, max: 1.0, fade: 0.1 }];
    assert_eq!(layers::problems(&[layer.clone()], 63, 256), vec![]);
    let g = compile_terrain(&[layer.clone()]).unwrap().graph;
    assert_eq!(g.ocean_cap(), Some(64.0 + 16.0 + 4.0));
    assert!(g.reads_regions());
    assert!(g.nodes.iter().any(|n| n.kind == NodeKind::RegionField && n.param("field") == 4.0 && n.param("region") == 2.0));
    assert_eq!(g.problems(GraphDomain::Terrain), vec![]);
    // a curve input
    let curve = TerrainLayer::new(LayerKind::Curve {
        input: CurveSource::OceanDistance { cap: 96.0 },
        points: vec![CurvePoint { at: 0.0, offset: 30.0 }, CurvePoint { at: 96.0, offset: 0.0 }],
        smooth: true,
    });
    let g = compile_terrain(&[curve]).unwrap().graph;
    assert_eq!(g.ocean_cap(), Some(96.0));
    assert!(!g.reads_regions());
    // a plain stack reads neither
    let g = compile_terrain(&[TerrainLayer::new(LayerKind::Noise { shape: NoiseShape::Plain, scale: 128.0, octaves: 2, amplitude: 20.0 })]).unwrap().graph;
    assert_eq!((g.ocean_cap(), g.reads_regions()), (None, false));
}
