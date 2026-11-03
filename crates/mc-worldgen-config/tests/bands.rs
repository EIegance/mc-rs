//! Vertical biomes in the config (WG-E1): the band rules and band biomes, their hash, validation, registry ids and the presets.

use mc_worldgen_config::*;

fn tall() -> WorldgenConfig {
    preset("tall-mountains").unwrap()
}

fn paths(issues: &[Issue]) -> Vec<String> {
    let mut v: Vec<String> = issues.iter().map(|i| i.path.clone()).collect();
    v.dedup();
    v
}

fn bad(edit: &dyn Fn(&mut GenConfig)) -> Vec<String> {
    let mut c = tall();
    edit(&mut c.gen);
    paths(&c.validate())
}

#[test]
fn a_config_without_bands_hashes_as_before() {
    let v = WorldgenConfig::vanilla();
    assert!(v.gen.bands.is_empty() && v.gen.band_biomes.is_empty());
    assert!(!v.hash_input().contains("band"), "the empty band keys are left out of the hash");
    // the full document still lists them (an explicit empty list)
    assert!(v.canonical_json().contains("\"bands\":[]") && v.canonical_json().contains("\"band_biomes\":[]"));
    // a file that predates them loads to the same config and the same hash
    let old = r#"{"format":1,"name":"vanilla"}"#;
    assert_eq!(WorldgenConfig::load(old).unwrap().content_hash(), v.content_hash());
    // every preset that has no bands keeps its hash when it takes a round trip through the new document
    for id in older_preset_ids().filter(|i| *i != "tall-mountains" && *i != "beta-1.7.3") {
        let p = preset(id).unwrap();
        assert!(!p.hash_input().contains("band"), "{id}");
    }
}

#[test]
fn tall_mountains_has_both_example_bands_and_validates() {
    let t = tall();
    assert!(t.validate().is_empty(), "{:?}", t.validate());
    assert_eq!(t.gen.band_biomes.iter().map(|b| (b.name.as_str(), b.id)).collect::<Vec<_>>(), [("deep_caverns", 40), ("frozen_peaks", 41)]);
    assert_eq!(t.gen.bands.iter().map(|r| r.biome.as_str()).collect::<Vec<_>>(), ["deep_caverns", "frozen_peaks"]);
    assert_eq!(t.gen.surface.snow_line, 0, "the snow line is replaced by the band biome");
    // the hash covers the bands; the classic preset is the old definition and differs
    let classic = preset("tall-mountains-classic").unwrap();
    assert_ne!(t.content_hash(), classic.content_hash());
    assert_eq!(classic.gen.surface.snow_line, 330);
    assert!(classic.gen.bands.is_empty());
    // changing a band number changes the hash
    let mut edited = t.clone();
    edited.gen.bands[1].above = Some(210);
    assert_ne!(edited.content_hash(), t.content_hash());
    // the document round-trips with its bands
    let back = WorldgenConfig::from_json_str(&t.canonical_json()).unwrap();
    assert_eq!(back, t);
    assert_eq!(WorldgenConfig::from_json_str(&t.pretty_json()).unwrap().content_hash(), t.content_hash());
    // the legacy list is not offered to the player but resolves
    assert!(!preset_ids().any(|i| i == "tall-mountains-classic") && LEGACY_PRESET_IDS.contains(&"tall-mountains-classic"));
}

#[test]
fn the_example_biomes_carry_their_climate_colours_and_spawn_lists() {
    let t = tall();
    let deep = t.gen.band_biome_named("deep_caverns").unwrap();
    let peaks = t.gen.band_biome(41).unwrap();
    assert_eq!((deep.title.as_str(), peaks.title.as_str()), ("Deep Caverns", "Frozen Peaks"));
    assert!(peaks.temperature <= 0.15 && peaks.snowy);
    assert!(!deep.snowy && !deep.rainy && deep.temperature > 0.15);
    assert!(deep.spawns.monsters.iter().any(|e| e.name == "CaveSpider") && deep.spawns.creatures.is_empty());
    assert_ne!(deep.colors, peaks.colors);
    // the rules: below 0 anywhere; above 200 on mountains where the surface is at 200 or more
    let (r0, r1) = (&t.gen.bands[0], &t.gen.bands[1]);
    assert_eq!((r0.below, r0.above), (Some(0), None));
    assert_eq!((r1.above, r1.where_surface_above), (Some(200), Some(200)));
    assert!(r1.parents.contains(&biome::EXTREME_HILLS));
}

#[test]
fn a_rule_covers_whole_cells_judged_by_the_centre_column() {
    let r = BandRule::frozen_peaks();
    let hills = biome::EXTREME_HILLS;
    assert!(r.matches(200, hills, 250));
    assert!(!r.matches(196, hills, 250), "a cell starting under 200 is not entirely above it");
    assert!(!r.matches(200, hills, 199), "the surface must reach 200");
    assert!(!r.matches(200, biome::PLAINS, 250), "only the parents");
    let d = BandRule::deep_caverns();
    assert!(d.matches(-4, biome::PLAINS, 0) && d.matches(-128, biome::OCEAN, 0));
    assert!(!d.matches(0, biome::PLAINS, 0), "the cell 0..3 is not under 0");
    // a rule with a range
    let both = BandRule { biome: "x".into(), below: Some(100), above: Some(40), where_surface_above: None, parents: vec![] };
    assert!(both.matches(40, 1, 0) && both.matches(96, 1, 0) && !both.matches(100, 1, 0) && !both.matches(36, 1, 0));
}

#[test]
fn validation_names_the_offending_key() {
    assert_eq!(bad(&|g| g.bands[0].biome = "nothing".into()), ["bands[0].biome"]);
    assert_eq!(bad(&|g| { g.bands[1].above = None; g.bands[1].below = None }), ["bands[1]"]);
    assert_eq!(bad(&|g| g.bands[1].above = Some(900)), ["bands[1].above"]);
    assert_eq!(bad(&|g| g.bands[1].below = Some(150)), ["bands[1]"], "above 200, below 150: no cell is in both");
    assert_eq!(bad(&|g| g.bands[1].parents = vec![200]), ["bands[1].parents[0]"]);
    assert_eq!(bad(&|g| { g.band_biomes[0].id = 41; g.band_biomes[0].decorator.biome = 41 }), ["band_biomes[1].id"], "an id twice");
    assert_eq!(bad(&|g| { g.band_biomes[0].id = 10; g.band_biomes[0].decorator.biome = 10 }), ["band_biomes[0].id"], "vanilla ids are not for bands");
    assert_eq!(bad(&|g| g.band_biomes[1].name = "deep_caverns".into()), ["band_biomes[1].name", "bands[1].biome"]);
    assert_eq!(bad(&|g| g.band_biomes[0].name = "Deep Caverns".into()), ["band_biomes[0].name", "bands[0].biome"]);
    assert_eq!(bad(&|g| g.band_biomes[0].temperature = 9.0), ["band_biomes[0].temperature"]);
    assert_eq!(bad(&|g| g.band_biomes[0].top_block = 0), ["band_biomes[0].top_block"]);
    assert_eq!(bad(&|g| g.band_biomes[0].colors.sky = 0x1000000), ["band_biomes[0].colors.sky"]);
    assert_eq!(bad(&|g| g.band_biomes[1].decorator.biome = 7), ["band_biomes[1].decorator.biome"]);
    assert_eq!(bad(&|g| g.band_biomes[0].spawns.monsters[0].name = "Ghast".into()), ["band_biomes[0].spawns.monsters[0].name"]);
    assert_eq!(bad(&|g| g.band_biomes[0].spawns.monsters[0].weight = 0), ["band_biomes[0].spawns.monsters[0].weight"]);
    // (WG-F1) a defined biome may be a row of the table: it is then a surface biome
    assert!(bad(&|g| g.layers.biome_table.push((41, 1.0))).is_empty());
}

#[test]
fn a_rule_file_lists_only_what_it_sets() {
    let text = r#"{"format":1,"band_biomes":[],"bands":[]}"#;
    assert_eq!(WorldgenConfig::load(text).unwrap().content_hash(), WorldgenConfig::vanilla().content_hash());
    // unknown keys in a rule are refused
    let mut v: serde_json::Value = serde_json::from_str(&tall().canonical_json()).unwrap();
    v["bands"][1]["abov"] = serde_json::json!(5);
    assert!(matches!(WorldgenConfig::from_value(v), Err(ConfigError::Structure(_))));
    // a file may leave out the optional keys of a rule
    let mut v: serde_json::Value = serde_json::from_str(&tall().canonical_json()).unwrap();
    v["bands"] = serde_json::json!([{"biome": "deep_caverns", "below": -20}]);
    let c = WorldgenConfig::from_value(v).unwrap();
    assert!(c.validate().is_empty(), "{:?}", c.validate());
    assert_eq!(c.gen.bands, [BandRule { biome: "deep_caverns".into(), below: Some(-20), above: None, where_surface_above: None, parents: vec![] }]);
}

#[test]
fn the_world_registry_gives_the_band_biomes_their_ids_for_good() {
    let dir = tempfile::tempdir().unwrap();
    let store = WorldGenStore::create(dir.path(), &tall()).unwrap();
    assert_eq!(store.registry().id("deep_caverns"), Some(40));
    assert_eq!(store.registry().id("frozen_peaks"), Some(41));
    let again = WorldGenStore::open(dir.path()).unwrap().unwrap();
    assert_eq!(again.registry().id("frozen_peaks"), Some(41));
    assert_eq!(again.active_config().unwrap(), tall());

    // another config that wants id 40 for another name is refused, and nothing is written
    let mut clash = tall();
    clash.gen.band_biomes[1].name = "other".into();
    clash.gen.band_biomes[1].id = 40;
    clash.gen.band_biomes[0].id = 42;
    clash.gen.band_biomes[0].decorator.biome = 42;
    clash.gen.bands[1].biome = "other".into();
    let mut store = WorldGenStore::open(dir.path()).unwrap().unwrap();
    let before = store.versions().len();
    let err = store.add_version(&clash).unwrap_err().to_string();
    assert!(err.contains("deep_caverns") || err.contains("40"), "{err}");
    assert_eq!(store.versions().len(), before);

    // a new band biome with a free id registers
    let mut more = tall();
    let mut extra = BandBiome::frozen_peaks();
    extra.name = "high_meadow".into();
    extra.id = 45;
    extra.decorator.biome = 45;
    more.gen.band_biomes.push(extra);
    more.gen.bands.push(BandRule { biome: "high_meadow".into(), below: None, above: Some(300), where_surface_above: None, parents: vec![] });
    store.add_version(&more).unwrap();
    assert_eq!(store.registry().id("high_meadow"), Some(45));
    assert_eq!(WorldGenStore::open(dir.path()).unwrap().unwrap().registry().id("high_meadow"), Some(45));
}
