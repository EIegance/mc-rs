//! Surface biomes and their placement in the config (WG-F1): hash neutrality, the file format, validation, registry ids.

use mc_worldgen_config::*;

fn base() -> WorldgenConfig {
    WorldgenConfig::vanilla()
}

/// A config with one custom surface biome and every kind of placement.
fn with_surface() -> WorldgenConfig {
    let mut c = base();
    let mut a = BandBiome::frozen_peaks();
    a.name = "crystal_forest".into();
    a.id = 40;
    a.decorator.biome = 40;
    a.base_height = Some(0.4);
    a.height_variation = Some(0.8);
    let mut b = a.clone();
    b.name = "volcano_isle".into();
    b.id = 41;
    b.decorator.biome = 41;
    let mut m = a.clone();
    m.name = "meadow".into();
    m.id = 42;
    m.decorator.biome = 42;
    c.gen.band_biomes = vec![a, b, m];
    c.gen.layers.placements = vec![BiomePlacement { biome: 40, climate: Climate::Temperate, weight: 2.5 }];
    c.gen.layers.rare_variants = vec![RareVariant { biome: 41, odds: 80.0, parents: vec![0], neighbours: vec![], min_size: 1, shore: Some(16) }];
    c.gen.layers.sub_biomes = vec![SubBiomeRule { parent: 1, biome: 42, odds: 3.0 }];
    c
}

fn paths(issues: &[Issue]) -> Vec<String> {
    let mut v: Vec<String> = issues.iter().map(|i| i.path.clone()).collect();
    v.dedup();
    v
}

fn bad(edit: &dyn Fn(&mut GenConfig)) -> Vec<String> {
    let mut c = with_surface();
    edit(&mut c.gen);
    paths(&c.validate())
}

#[test]
fn a_config_without_placements_hashes_and_prints_as_before() {
    let v = base();
    assert_eq!(v.content_hash(), "15e51225ee32624c");
    let text = v.hash_input();
    for key in ["placements", "rare_variants", "sub_biomes", "base_height", "height_variation"] {
        assert!(!text.contains(key), "{key} is left out while empty");
    }
    // the document still lists the (empty) placement lists, so a page can edit them
    assert!(v.canonical_json().contains("\"placements\":[]"));
    // files that predate them load to the same config
    let old = r#"{"format":1,"name":"vanilla"}"#;
    assert_eq!(WorldgenConfig::load(old).unwrap(), v);
    for id in preset_ids() {
        let p = preset(id).unwrap();
        assert!(!p.hash_input().contains("placements"), "{id}");
    }
}

#[test]
fn the_placement_lists_round_trip_and_change_the_hash() {
    let c = with_surface();
    assert!(c.validate().is_empty(), "{:?}", c.validate());
    let back = WorldgenConfig::from_json_str(&c.canonical_json()).unwrap();
    assert_eq!(back, c);
    assert_eq!(WorldgenConfig::from_json_str(&c.pretty_json()).unwrap().content_hash(), c.content_hash());
    assert_ne!(c.content_hash(), base().content_hash());
    for edit in [
        (|g: &mut GenConfig| g.layers.placements[0].weight = 3.0) as fn(&mut GenConfig),
        |g| g.layers.placements[0].climate = Climate::Any,
        |g| g.layers.rare_variants[0].odds = 81.0,
        |g| g.layers.rare_variants[0].min_size = 2,
        |g| g.layers.sub_biomes[0].odds = 4.0,
        |g| g.band_biomes[0].base_height = Some(0.5),
    ] {
        let mut e = c.clone();
        edit(&mut e.gen);
        assert_ne!(e.content_hash(), c.content_hash());
    }
    // a file lists only what it sets: the lists sit inside "layers"
    let mut f: serde_json::Value = serde_json::from_str(&c.canonical_json()).unwrap();
    f["layers"] = serde_json::json!({"placements": [{"biome": 40, "climate": "cold", "weight": 4}]});
    let loaded = WorldgenConfig::from_value(f).unwrap();
    assert_eq!(loaded.gen.layers.placements, [BiomePlacement { biome: 40, climate: Climate::Cold, weight: 4.0 }]);
    assert_eq!(loaded.gen.layers.biome_table, base().gen.layers.biome_table);
    assert!(loaded.gen.layers.rare_variants.is_empty());
    // unknown keys are refused
    let mut v: serde_json::Value = serde_json::from_str(&c.canonical_json()).unwrap();
    v["layers"]["rare_variants"][0]["oddss"] = serde_json::json!(5);
    assert!(matches!(WorldgenConfig::from_value(v), Err(ConfigError::Structure(_))));
}

#[test]
fn surface_biomes_get_ids_from_the_registry_like_band_biomes() {
    let c = with_surface();
    let dir = tempfile::tempdir().unwrap();
    let mut store = WorldGenStore::create(dir.path(), &base()).unwrap();
    assert!(store.add_version(&c).unwrap() >= 1);
    let reg = store.registry();
    assert_eq!((reg.id("crystal_forest"), reg.id("volcano_isle"), reg.id("meadow")), (Some(40), Some(41), Some(42)));
    // a second config may not reuse an id for another name
    let mut other = c.clone();
    other.gen.band_biomes[0].name = "other_name".into();
    assert!(store.add_version(&other).is_err());
}

#[test]
fn validation_names_the_offending_key() {
    assert!(bad(&|_| {}).is_empty());
    assert_eq!(bad(&|g| g.layers.placements[0].biome = 99), ["layers.placements[0].biome"]);
    assert_eq!(bad(&|g| g.layers.placements[0].biome = 3), ["layers.placements[0].biome"], "a vanilla biome is not a custom row");
    assert_eq!(bad(&|g| g.layers.placements.push(BiomePlacement { biome: 40, climate: Climate::Cold, weight: 1.0 })), ["layers.placements[1].biome"], "one row per biome");
    assert_eq!(bad(&|g| g.layers.placements[0].weight = -1.0), ["layers.placements[0].weight"]);
    assert_eq!(bad(&|g| g.layers.placements[0].weight = 0.00001), ["layers.placements[0].weight"]);
    assert_eq!(bad(&|g| g.layers.rare_variants[0].odds = 0.5), ["layers.rare_variants[0].odds"]);
    assert_eq!(bad(&|g| g.layers.rare_variants[0].parents.clear()), ["layers.rare_variants[0].parents"]);
    assert_eq!(bad(&|g| g.layers.rare_variants[0].parents = vec![41]), ["layers.rare_variants[0].parents[0]"], "its own parent");
    assert_eq!(bad(&|g| g.layers.rare_variants[0].parents = vec![77]), ["layers.rare_variants[0].parents[0]"]);
    assert_eq!(bad(&|g| g.layers.rare_variants[0].neighbours = vec![-3]), ["layers.rare_variants[0].neighbours[0]"]);
    assert_eq!(bad(&|g| g.layers.rare_variants[0].min_size = 9), ["layers.rare_variants[0].min_size"]);
    assert_eq!(bad(&|g| g.layers.rare_variants[0].shore = Some(500)), ["layers.rare_variants[0].shore"]);
    assert_eq!(bad(&|g| g.layers.rare_variants[0].biome = 12), ["layers.rare_variants[0].biome"]);
    assert_eq!(bad(&|g| g.layers.sub_biomes[0].odds = 0.0), ["layers.sub_biomes[0].odds"]);
    assert_eq!(bad(&|g| g.layers.sub_biomes[0].biome = 1), ["layers.sub_biomes[0].biome"], "not defined as a custom biome");
    assert_eq!(bad(&|g| g.layers.sub_biomes[0].parent = 42), ["layers.sub_biomes[0].biome"], "a sub-biome differs from its parent");
    assert_eq!(bad(&|g| g.layers.sub_biomes[0].parent = 250), ["layers.sub_biomes[0].parent"]);
    assert_eq!(bad(&|g| g.band_biomes[0].base_height = Some(-5.0)), ["band_biomes[0].base_height"]);
    assert_eq!(bad(&|g| g.band_biomes[0].height_variation = Some(9.0)), ["band_biomes[0].height_variation"]);
}

#[test]
fn a_surface_biome_may_be_a_table_row_and_a_band_parent() {
    let mut c = with_surface();
    // the table can name a defined biome directly (it is then a surface biome without a placement row)
    c.gen.layers.placements.clear();
    c.gen.layers.biome_table.push((40, 2.0));
    assert!(c.validate().is_empty(), "{:?}", c.validate());
    // a band rule may name a surface biome as its parent column biome
    c.gen.bands.push(BandRule { biome: "meadow".into(), below: None, above: Some(100), where_surface_above: None, parents: vec![40] });
    assert!(c.validate().is_empty(), "{:?}", c.validate());
    // the decorator comes from the definition
    assert_eq!(c.gen.decorator(40).biome, 40);
}

#[test]
fn the_creatures_list_of_a_surface_biome_takes_animals_only() {
    // chunk population places animals; a monster, bat or squid in `creatures` used to pass and crash the first chunk of the biome
    for name in ["Bat", "Squid", "Zombie", "Ocelot", "Slime"] {
        assert_eq!(bad(&|g| g.band_biomes[0].spawns.creatures = vec![SpawnEntry::new(name, 10, 1, 2)]), ["band_biomes[0].spawns.creatures[0].name"], "{name}");
    }
    for name in POPULATION_ANIMALS {
        assert!(bad(&|g| g.band_biomes[0].spawns.creatures = vec![SpawnEntry::new(name, 10, 1, 2)]).is_empty(), "{name}");
    }
    // the same mobs stay fine in the lists that the spawner's tick reads
    assert!(bad(&|g| g.band_biomes[0].spawns.monsters = vec![SpawnEntry::new("Zombie", 10, 1, 2)]).is_empty());
    assert!(bad(&|g| g.band_biomes[0].spawns.ambient = vec![SpawnEntry::new("Bat", 10, 1, 2)]).is_empty());
    assert!(bad(&|g| g.band_biomes[0].spawns.water = vec![SpawnEntry::new("Squid", 10, 1, 2)]).is_empty());
}
