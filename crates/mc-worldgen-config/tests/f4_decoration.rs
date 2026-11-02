//! The decoration toolkit in the config (WG-F4): hash neutrality, the file format, validation.

use mc_worldgen_config::*;

fn with_decorated() -> WorldgenConfig {
    let mut c = WorldgenConfig::vanilla();
    let mut a = BandBiome::frozen_peaks();
    a.name = "glade".into();
    a.id = 40;
    a.decorator.biome = 40;
    a.base_height = Some(0.2);
    a.height_variation = Some(0.4);
    let mut ore = FeatureRule::new(FeatureKind::Ore, 8.0);
    ore.block = Some(57);
    ore.size = Some(6);
    ore.y = Some(YRange::new(10, 40));
    let mut reeds = FeatureRule::new(FeatureKind::Reeds, 0.5);
    reeds.place = Placement::Underwater;
    a.decoration = Some(DecorationExt {
        trees: vec![TreeWeight { tree: TreeKind::Birch, weight: 3 }, TreeWeight { tree: TreeKind::BigOak, weight: 1 }],
        features: vec![FeatureRule::new(FeatureKind::Rose, 4.0), ore, reeds],
        ..DecorationExt::default()
    });
    a.structures = BiomeStructures { villages: true, witch_hut: true, ..Default::default() };
    a.colors.fog = Some(0xAABBCC);
    c.gen.band_biomes = vec![a];
    c.gen.layers.placements = vec![BiomePlacement { biome: 40, climate: Climate::Any, weight: 1.0 }];
    c
}

fn bad(edit: &dyn Fn(&mut BandBiome)) -> Vec<String> {
    let mut c = with_decorated();
    edit(&mut c.gen.band_biomes[0]);
    let mut v: Vec<String> = c.validate().iter().map(|i| i.path.clone()).collect();
    v.dedup();
    v
}

fn ext(b: &mut BandBiome) -> &mut DecorationExt {
    b.decoration.as_mut().unwrap()
}

#[test]
fn configs_without_f4_fields_hash_and_print_as_before() {
    assert_eq!(WorldgenConfig::vanilla().content_hash(), "15e51225ee32624c");
    let mut c = with_decorated();
    let with = c.hash_input();
    for key in ["decoration", "structures", "fog", "big_oak", "underwater", "witch_hut"] {
        assert!(with.contains(key), "{key}");
    }
    // the F3 form of the same biome: the keys leave the document
    c.gen.band_biomes[0].decoration = None;
    c.gen.band_biomes[0].structures = BiomeStructures::default();
    c.gen.band_biomes[0].colors.fog = None;
    let _ = c.hash_input();
    let band = serde_json::to_value(&c.gen.band_biomes[0]).unwrap();
    assert!(band.get("decoration").is_none() && band.get("structures").is_none() && band["colors"].get("fog").is_none(), "left out while absent: {band}");
    let vanilla = serde_json::to_value(&WorldgenConfig::vanilla().gen.decoration).unwrap();
    assert!(vanilla.get("trees").is_none(), "the global decoration rules are another thing");
    // an empty decoration object says "decorated, nothing yet" and prints as such
    c.gen.band_biomes[0].decoration = Some(DecorationExt::default());
    assert!(serde_json::to_value(&c.gen.band_biomes[0]).unwrap().get("decoration").is_some_and(|d| d.as_object().is_some_and(|o| o.is_empty())));
}

#[test]
fn a_decorated_config_survives_a_round_trip_and_validates() {
    let c = with_decorated();
    assert_eq!(c.validate(), Vec::<Issue>::new());
    let text = c.canonical_json();
    let back = WorldgenConfig::load(&text).unwrap();
    assert_eq!(back, c);
    assert_eq!(back.content_hash(), c.content_hash());
    assert_eq!(back.gen.band_biomes[0].colors.fog_or_sky(), 0xAABBCC);
    // a rule needs only its feature and count
    let mut doc: serde_json::Value = serde_json::from_str(&text).unwrap();
    doc["band_biomes"][0]["decoration"]["features"] = serde_json::json!([{"feature": "cactus", "count": 2}]);
    let partial = WorldgenConfig::load(&doc.to_string()).unwrap();
    let r = &partial.gen.band_biomes[0].decoration.as_ref().unwrap().features[0];
    assert_eq!((r.feature, r.count, r.y, r.place, r.block, r.size), (FeatureKind::Cactus, 2.0, None, Placement::Anywhere, None, None));
    // an unknown feature or key is refused
    assert!(matches!(WorldgenConfig::load(&text.replace("\"rose\"", "\"orchid\"")), Err(ConfigError::Structure(_))));
    assert!(matches!(WorldgenConfig::load(&text.replace("\"villages\"", "\"village\"")), Err(ConfigError::Structure(_))));
    // the fog colour is the sky's while absent
    let mut plain = with_decorated();
    plain.gen.band_biomes[0].colors.fog = None;
    assert_eq!(plain.gen.band_biomes[0].colors.fog_or_sky(), plain.gen.band_biomes[0].colors.sky);
}

#[test]
fn the_decoration_numbers_are_range_checked() {
    assert_eq!(bad(&|b| ext(b).trees[1].tree = TreeKind::Birch), ["band_biomes[0].decoration.trees[1].tree"]);
    assert_eq!(bad(&|b| ext(b).trees[0].weight = 0), ["band_biomes[0].decoration.trees[0].weight"]);
    assert_eq!(bad(&|b| ext(b).trees[0].weight = 5000), ["band_biomes[0].decoration.trees[0].weight"]);
    assert_eq!(bad(&|b| ext(b).features[0].count = -1.0), ["band_biomes[0].decoration.features[0].count"]);
    assert_eq!(bad(&|b| ext(b).features[0].count = 9000.0), ["band_biomes[0].decoration.features[0].count"]);
    assert_eq!(bad(&|b| ext(b).features[1].y = Some(YRange::new(50, 20))), ["band_biomes[0].decoration.features[1].y"]);
    assert_eq!(bad(&|b| ext(b).features[1].block = Some(7000)), ["band_biomes[0].decoration.features[1].block"]);
    assert_eq!(bad(&|b| ext(b).features[1].size = Some(200)), ["band_biomes[0].decoration.features[1].size"]);
    // a block or size on a feature that has none
    assert_eq!(bad(&|b| ext(b).features[0].block = Some(57)), ["band_biomes[0].decoration.features[0].block"]);
    assert_eq!(bad(&|b| ext(b).features[0].size = Some(3)), ["band_biomes[0].decoration.features[0].size"]);
    // a patch may not outgrow the chunks a population has loaded
    assert_eq!(bad(&|b| ext(b).features.push({ let mut r = FeatureRule::new(FeatureKind::SandPatch, 1.0); r.size = Some(40); r })), ["band_biomes[0].decoration.features[3].size"]);
    // too many
    assert_eq!(bad(&|b| ext(b).features = vec![FeatureRule::new(FeatureKind::Grass, 1.0); MAX_FEATURE_RULES + 1]), ["band_biomes[0].decoration.features"]);
    // the fog colour is a 24-bit colour
    assert_eq!(bad(&|b| b.colors.fog = Some(0x1FF_FFFF)), ["band_biomes[0].colors.fog"]);
    assert_eq!(bad(&|b| b.colors.fog = None), Vec::<String>::new());
}
