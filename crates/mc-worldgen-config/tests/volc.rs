//! WG-VOLC: the config side of the volcano anchor. The `Cone` layer kind and the `Cavity` carver kind are optional keys: absent they change neither
//! the document nor the content hash (the vanilla pin `15e51225ee32624c` and the frozen rows are checked by their own tests).

use mc_worldgen_config::{
    compile_terrain, validate, BandBiome, Cavity, ConeSpec, ExtraCarver, ExtraKind, GenConfig, LayerKind, NodeKind, RegionDef, RegionInterior, RingBand, TerrainLayer,
};

fn cone_layer() -> TerrainLayer {
    TerrainLayer::new(LayerKind::Cone(ConeSpec { region: 1, ..ConeSpec::default() })).named("Volcano")
}

fn region() -> RegionDef {
    let mut r = RegionDef::new(
        "volcano",
        RegionInterior::Rings { rings: vec![RingBand { biome: 1, from: 0.0, to: 0.42 }, RingBand { biome: 4, from: 0.42, to: 1.0 }], wobble: 0.0 },
    );
    r.spacing = 4096;
    r.radius = [480.0, 700.0];
    r
}

fn paths(c: &GenConfig) -> Vec<String> {
    validate(c).into_iter().map(|i| i.path).collect()
}

fn tall() -> GenConfig {
    let mut c = GenConfig::default();
    c.terrain.max_height = 256;
    c
}

#[test]
fn a_cone_layer_compiles_to_one_cone_node_with_the_spec_as_parameters() {
    let c = compile_terrain(&[cone_layer()]).expect("compiles");
    let n: Vec<_> = c.graph.nodes.iter().filter(|n| n.kind == NodeKind::Cone).collect();
    assert_eq!(n.len(), 1);
    assert_eq!(n[0].param("region"), 1.0);
    assert_eq!(n[0].param("radius_hi"), 280.0);
    assert_eq!(n[0].param("crater_depth"), 34.0);
    assert!(c.graph.reads_regions());
    assert!(c.graph.problems(mc_worldgen_config::GraphDomain::Terrain).is_empty(), "{:?}", c.graph.problems(mc_worldgen_config::GraphDomain::Terrain));
}

#[test]
fn a_cone_in_a_biome_validates_and_bad_numbers_are_named() {
    let mut c = tall();
    let mut b = BandBiome::frozen_peaks();
    b.layers = vec![cone_layer()];
    c.band_biomes.push(b);
    c.layers.regions.push(region());
    assert!(validate(&c).is_empty(), "{:?}", validate(&c));
    // the rim must fit under the world
    let mut low = c.clone();
    low.terrain.max_height = 128;
    assert!(paths(&low).iter().any(|p| p.contains("layers[0].kind.height[1]")), "{:?}", paths(&low));
    // a crater wider than the foot allows, a deeper crater than the cone
    for (name, f) in [
        ("crater_radius", Box::new(|s: &mut ConeSpec| s.crater_radius = 150.0) as Box<dyn Fn(&mut ConeSpec)>),
        ("crater_depth", Box::new(|s: &mut ConeSpec| s.crater_depth = 120.0)),
        ("profile", Box::new(|s: &mut ConeSpec| s.profile = 0.5)),
        ("roughness", Box::new(|s: &mut ConeSpec| s.roughness = 0.9)),
        ("radius", Box::new(|s: &mut ConeSpec| s.radius = [300.0, 200.0])),
    ] {
        let mut bad = c.clone();
        if let LayerKind::Cone(s) = &mut bad.band_biomes[0].layers[0].kind {
            f(s);
        }
        assert!(paths(&bad).iter().any(|p| p.ends_with(name)), "{name}: {:?}", paths(&bad));
    }
}

#[test]
fn the_cone_and_the_cavity_round_trip_and_stay_out_of_a_plain_config() {
    let plain = GenConfig::default();
    let text = serde_json::to_string(&plain).unwrap();
    assert!(!text.contains("cavity") && !text.contains("cone"));
    let mut c = tall();
    let mut e = ExtraCarver::new(ExtraKind::Cavity, false);
    e.cavity.as_mut().unwrap().ground_y = 66;
    c.carvers.extra.push(e.clone());
    let s = serde_json::to_string(&c).unwrap();
    let back: GenConfig = serde_json::from_str(&s).unwrap();
    assert_eq!(back.carvers.extra[0], e);
    // a stack with a cone round-trips
    let mut b = BandBiome::frozen_peaks();
    b.layers = vec![cone_layer()];
    let back: BandBiome = serde_json::from_str(&serde_json::to_string(&b).unwrap()).unwrap();
    assert_eq!(back.layers, b.layers);
}

#[test]
fn the_cavity_carver_is_checked() {
    let mut c = tall();
    c.layers.regions.push(region());
    let mut e = ExtraCarver::new(ExtraKind::Cavity, false);
    e.cavity.as_mut().unwrap().cone.region = 1;
    e.cavity.as_mut().unwrap().ground_y = 66;
    c.carvers.extra.push(e.clone());
    assert!(validate(&c).is_empty(), "{:?}", validate(&c));
    // missing settings, settings on the wrong kind, a region that is not there
    let mut none = c.clone();
    none.carvers.extra[0].cavity = None;
    assert!(paths(&none).contains(&"carvers.extra[0].cavity".to_string()));
    let mut wrong = c.clone();
    wrong.carvers.extra[0] = ExtraCarver { cavity: Some(Cavity::new(ConeSpec::default())), ..ExtraCarver::new(ExtraKind::Caverns, false) };
    assert!(paths(&wrong).contains(&"carvers.extra[0].cavity".to_string()));
    let mut gone = c.clone();
    gone.carvers.extra[0].cavity.as_mut().unwrap().cone.region = 3;
    assert!(paths(&gone).iter().any(|p| p.ends_with("cone.region")));
    // the hollow must stay narrower than the crater at the top, and the ledges need room above the lava
    let mut wide = c.clone();
    wide.carvers.extra[0].cavity.as_mut().unwrap().radius_top = 40.0;
    assert!(paths(&wide).iter().any(|p| p.ends_with("radius_top")));
    let mut squeezed = c.clone();
    squeezed.carvers.extra[0].min_y = 120;
    assert!(paths(&squeezed).iter().any(|p| p.ends_with("cavity.ledges")), "{:?}", paths(&squeezed));
    // there is no volcano in the deep band
    let mut deep = c.clone();
    deep.deep.carvers.extra.push(e);
    assert!(paths(&deep).iter().any(|p| p.starts_with("deep.carvers.extra[0]")), "{:?}", paths(&deep));
}
