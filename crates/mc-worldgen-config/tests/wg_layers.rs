//! WG-LAYERS: layer stacks in the config document: absent = the old text and hash, present = round trip, validation, hidden layers are an edit,
//! old graph / shaping documents keep loading and convert exactly, packs carry them.

use mc_worldgen_config::graph::{starter_caves, starter_terrain};
use mc_worldgen_config::pack::{read_pack, write_pack, PackMeta};
use mc_worldgen_config::*;

fn biome() -> BandBiome {
    let mut a = BandBiome::frozen_peaks();
    a.name = "mesa".into();
    a.id = 40;
    a.decorator.biome = 40;
    a.base_height = Some(0.3);
    a.height_variation = Some(0.4);
    a
}

fn with(b: BandBiome) -> WorldgenConfig {
    let mut c = WorldgenConfig::vanilla();
    c.gen.terrain.max_height = 256;
    c.gen.band_biomes = vec![b];
    c.gen.layers.placements = vec![BiomePlacement { biome: 40, climate: Climate::Any, weight: 1.0 }];
    c
}

fn stack() -> Vec<TerrainLayer> {
    vec![
        TerrainLayer::new(LayerKind::Noise { shape: NoiseShape::Ridged, scale: 192.0, octaves: 4, amplitude: 40.0, warp: 0.0 }).named("Crags").with_salt(11),
        TerrainLayer { masks: vec![LayerMask::Height { min: 70.0, max: 140.0, fade: 12.0 }], strength: 0.5, ..TerrainLayer::new(LayerKind::Noise { shape: NoiseShape::Billow, scale: 96.0, octaves: 2, amplitude: 10.0, warp: 0.0 }) }.with_salt(12),
        TerrainLayer::new(LayerKind::Terraces(Terraces { step: 6.0, smoothness: 0.4 })),
    ]
}

#[test]
fn without_layers_the_document_and_the_hash_are_unchanged() {
    assert_eq!(WorldgenConfig::vanilla().content_hash(), "15e51225ee32624c");
    for id in older_preset_ids().chain(LEGACY_PRESET_IDS) {
        let c = preset(id).unwrap();
        assert!(!c.canonical_json().contains("layers\":["), "{id}");
        assert!(!c.canonical_json().contains("cave_layers"), "{id}");
    }
    let mut b = biome();
    b.layers = stack();
    let c = with(b);
    assert!(c.hash_input().contains("\"layers\":["));
    let mut plain = c.clone();
    plain.gen.band_biomes[0].layers.clear();
    assert!(!plain.canonical_json().contains("\"layers\":["));
}

#[test]
fn layers_survive_the_file_and_a_pack_and_a_hidden_layer_is_an_edit() {
    let mut b = biome();
    b.layers = stack();
    let c = with(b);
    assert_eq!(c.validate(), Vec::<Issue>::new());
    let back = WorldgenConfig::load(&c.canonical_json()).unwrap();
    assert_eq!(back, c);
    assert_eq!(back.content_hash(), c.content_hash());
    let bytes = write_pack(&c, &PackMeta { name: "Layers".into(), ..PackMeta::default() }, "test", None).unwrap();
    let pack = read_pack(&bytes).unwrap();
    assert_eq!(pack.config.gen.band_biomes[0].layers, c.gen.band_biomes[0].layers);
    // hiding a layer is an edit (the hash moves); a parameter at its default spelled out is not
    let mut hid = c.clone();
    hid.gen.band_biomes[0].layers[1].visible = false;
    assert_ne!(hid.content_hash(), c.content_hash());
    assert_eq!(hid.validate(), Vec::<Issue>::new());
    let mut v = c.to_value();
    let layer = &mut v["band_biomes"][0]["layers"][2];
    layer["blend"] = "add".into();
    layer["strength"] = 1.0.into();
    layer["visible"] = true.into();
    let spelled = WorldgenConfig::from_value(v).unwrap();
    assert_eq!(spelled.content_hash(), c.content_hash());
    // the positions of a legacy graph leave the hash, its parameters do not
    let mut l = biome();
    l.layers = vec![TerrainLayer::new(LayerKind::LegacyGraph { graph: starter_terrain("islands").unwrap() })];
    let lc = with(l);
    assert_eq!(lc.validate(), Vec::<Issue>::new());
    let mut moved = lc.clone();
    if let LayerKind::LegacyGraph { graph } = &mut moved.gen.band_biomes[0].layers[0].kind {
        for v in graph.ui.values_mut() {
            v[0] += 40;
        }
        assert!(!graph.ui.is_empty());
    }
    assert_eq!(moved.content_hash(), lc.content_hash());
    assert_ne!(moved.canonical_json(), lc.canonical_json());
}

#[test]
fn bad_layers_are_refused_with_the_path_of_the_layer() {
    let mut b = biome();
    b.layers = stack();
    b.layers[1].kind = LayerKind::Noise { shape: NoiseShape::Plain, scale: 3.0, octaves: 2, amplitude: 1.0, warp: 0.0 };
    let issues = with(b.clone()).validate();
    assert!(issues.iter().any(|i| i.path == "band_biomes[0].layers[1].kind.scale"), "{issues:?}");
    // layers and a graph / terms together
    let mut both = biome();
    both.layers = stack();
    both.graph = Some(starter_terrain("mesa").unwrap());
    assert!(with(both).validate().iter().any(|i| i.message.contains("layers or with a graph")));
    let mut terms = biome();
    terms.layers = stack();
    terms.shaping = Some(BiomeShaping { ridged: Some(NoiseTerm::new(100.0, 10.0, 2)), ..Default::default() });
    assert!(with(terms).validate().iter().any(|i| i.message.contains("layers or with shaping terms")));
    // only the blend radius may stay beside layers
    let mut rad = biome();
    rad.layers = stack();
    rad.shaping = Some(BiomeShaping { blend_radius: Some(24), ..Default::default() });
    assert_eq!(with(rad).validate(), Vec::<Issue>::new());
    // an unknown key is refused when the file is read
    let text = with({
        let mut b = biome();
        b.layers = stack();
        b
    })
    .canonical_json()
    .replace("\"name\":\"Crags\"", "\"name\":\"Crags\",\"bogus\":1");
    assert!(WorldgenConfig::load(&text).is_err());
}

#[test]
fn an_old_shaping_or_graph_document_loads_unchanged_and_converts_exactly() {
    // shaping terms
    let mut s = biome();
    s.shaping = Some(BiomeShaping {
        ridged: Some(NoiseTerm::new(128.0, 30.0, 3)),
        terraces: Some(Terraces { step: 8.0, smoothness: 0.25 }),
        peak_height: Some(150),
        overhang: Some(0.5),
        interior_rise: Some(InteriorRise::new(10.0, 80.0, 50.0)),
        blend_radius: Some(32),
        ..Default::default()
    });
    let c = with(s);
    let back = WorldgenConfig::load(&c.canonical_json()).unwrap();
    assert_eq!(back, c, "an old document is not rewritten");
    let mut conv = c.clone();
    assert!(conv.gen.band_biomes[0].convert_to_layers());
    assert_eq!(conv.validate(), Vec::<Issue>::new());
    let b = &conv.gen.band_biomes[0];
    assert_eq!(b.shaping, Some(BiomeShaping { blend_radius: Some(32), ..Default::default() }));
    assert!(b.layers.len() == 5 && b.graph.is_none());
    assert_eq!(b.terrain_graph().unwrap().semantic_key(), Graph::from_shaping(c.gen.band_biomes[0].shaping.as_ref().unwrap()).semantic_key());
    assert!(!conv.gen.band_biomes[0].convert_to_layers(), "converting twice does nothing");
    // a graph that is a chain becomes layers, a free graph one legacy layer, and each keeps its key
    for g in [Graph::from_shaping(c.gen.band_biomes[0].shaping.as_ref().unwrap()), starter_terrain("mountains").unwrap(), starter_terrain("mesa").unwrap(), starter_terrain("islands").unwrap()] {
        let mut gb = biome();
        gb.graph = Some(g.clone());
        let mut cc = with(gb);
        assert_eq!(WorldgenConfig::load(&cc.canonical_json()).unwrap(), cc);
        assert!(cc.gen.band_biomes[0].convert_to_layers());
        assert_eq!(cc.validate(), Vec::<Issue>::new(), "{g:?}");
        assert_eq!(cc.gen.band_biomes[0].terrain_graph().unwrap().semantic_key(), g.semantic_key());
        assert!(cc.gen.band_biomes[0].graph.is_none());
    }
    // a biome that shapes nothing converts to nothing
    let mut none = biome();
    assert!(!none.convert_to_layers() && none.layers.is_empty());
    let mut only_radius = biome();
    only_radius.shaping = Some(BiomeShaping { blend_radius: Some(20), ..Default::default() });
    assert!(!only_radius.convert_to_layers());
    // an all-hidden stack shapes nothing and has no graph
    let mut hid = biome();
    hid.layers = stack();
    hid.layers.iter_mut().for_each(|l| l.visible = false);
    assert!(!hid.has_layers() && hid.terrain_graph().is_none());
}

#[test]
fn cave_layers_are_valid_in_a_recipe_carver_only_and_a_recipe_converts() {
    let mut c = WorldgenConfig::vanilla();
    let mut e = ExtraCarver::new(ExtraKind::Recipe, false);
    let recipe = e.recipe.clone();
    assert!(e.to_cave_layers());
    assert!(e.recipe.is_empty() && e.cave_layers.len() == recipe.len());
    assert_eq!(e.field_graph().unwrap().semantic_key(), Graph::from_layers(&recipe).semantic_key());
    c.gen.carvers.extra = vec![e.clone()];
    assert_eq!(c.validate(), Vec::<Issue>::new());
    let back = WorldgenConfig::load(&c.canonical_json()).unwrap();
    assert_eq!(back, c);
    // hiding every layer is refused; layers beside a recipe or on another kind too
    let mut all_hidden = c.clone();
    all_hidden.gen.carvers.extra[0].cave_layers.iter_mut().for_each(|l| l.visible = false);
    assert!(all_hidden.validate().iter().any(|i| i.message.contains("at least one cave layer")));
    let mut both = c.clone();
    both.gen.carvers.extra[0].recipe = recipe.clone();
    assert!(both.validate().iter().any(|i| i.message.contains("only one of them")));
    let mut cheese = ExtraCarver::new(ExtraKind::Cheese, false);
    cheese.cave_layers = e.cave_layers.clone();
    let mut other = WorldgenConfig::vanilla();
    other.gen.carvers.extra = vec![cheese];
    assert!(other.validate().iter().any(|i| i.message.contains("only a recipe carver")));
    // a recipe graph converts, and a graph that is not a recipe stays
    let mut g = ExtraCarver::new(ExtraKind::Recipe, false);
    g.recipe.clear();
    g.graph = Some(starter_caves());
    assert!(g.to_cave_layers() && g.graph.is_none());
    let mut mask = c.clone();
    mask.gen.carvers.extra[0].cave_layers[0].masks = vec![CaveMask::Height { min: 8.0, max: 40.0, fade: 4.0 }, CaveMask::Noise { scale: 48.0, octaves: 2, threshold: 0.5, fade: 0.2, salt: None }];
    assert_eq!(mask.validate(), Vec::<Issue>::new());
    assert_ne!(mask.content_hash(), c.content_hash());
}
