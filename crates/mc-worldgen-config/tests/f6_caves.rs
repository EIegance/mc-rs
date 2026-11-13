//! WG-F6: the cave builder's and the deep layer editor's config fields: a document without them is the document of before (same value, same
//! hash), the new fields round-trip through files, the hash tells them apart, and the validator names what is out of range.

use mc_worldgen_config::*;
use serde_json::{json, Value};

const VANILLA_HASH: &str = "15e51225ee32624c";

/// The document of the F5 time: the F6 keys taken out.
fn old_document(cfg: &WorldgenConfig) -> Value {
    let mut v = cfg.to_value();
    fn strip(k: &mut Value) {
        let o = k.as_object_mut().unwrap();
        o.remove("liquid");
        o.remove("extra");
        k["caves"].as_object_mut().unwrap().remove("size");
        k["ravines"].as_object_mut().unwrap().remove("size");
    }
    strip(&mut v["carvers"]);
    strip(&mut v["deep"]["carvers"]);
    v["deep"].as_object_mut().unwrap().remove("stone_mix");
    v
}

#[test]
fn a_document_without_the_f6_keys_is_the_document_of_before() {
    for id in older_preset_ids().chain(LEGACY_PRESET_IDS) {
        let cfg = preset(id).unwrap();
        let old = WorldgenConfig::from_value(old_document(&cfg)).unwrap();
        assert_eq!(old, cfg, "{id}");
        assert_eq!(old.content_hash(), cfg.content_hash(), "{id}");
    }
    assert_eq!(WorldgenConfig::vanilla().content_hash(), VANILLA_HASH);
    // a partial file (three lines) still completes from the base
    let tiny = WorldgenConfig::from_value(json!({"format": FORMAT_VERSION, "carvers": {"caves": {"rarity": 3}}})).unwrap();
    assert_eq!(tiny.gen.carvers.caves.rarity, 3.0);
    assert_eq!(tiny.gen.carvers.caves.size, 1.0);
    assert!(tiny.gen.carvers.extra.is_empty());
}

#[test]
fn the_f6_defaults_leave_the_hash_input_free_of_the_new_keys() {
    let text = WorldgenConfig::vanilla().hash_input();
    for key in ["\"liquid\"", "\"extra\"", "\"stone_mix\"", "\"size\":1.0"] {
        assert!(!text.contains(key), "{key} in the hash input of vanilla");
    }
    // a non-default deep section (an older world's) keeps its hash too: strip the F6 defaults from it
    let mut cfg = WorldgenConfig::vanilla();
    cfg.gen.deep.ceiling_depth = 3;
    let text = cfg.hash_input();
    assert!(text.contains("\"deep\"") && !text.contains("\"stone_mix\"") && !text.contains("\"liquid\""));
}

fn builder_config() -> WorldgenConfig {
    let mut cfg = WorldgenConfig::vanilla();
    cfg.name = "caves".into();
    let g = &mut cfg.gen;
    g.carvers = apply_cave_preset(&g.carvers, "big-caverns", false).unwrap();
    g.carvers.extra.push(ExtraCarver { biomes: vec![3, 4], fill: Fill::Water, fill_level: 20, ..ExtraCarver::new(ExtraKind::Shafts, false) });
    g.carvers.caves.size = 1.5;
    g.carvers.ravines.size = 0.5;
    g.carvers.liquid = Fill::Water;
    g.deep.carvers = apply_cave_preset(&g.deep.carvers, "swiss-cheese", true).unwrap();
    g.deep.carvers.extra.push(ExtraCarver::new(ExtraKind::NoiseCaves, true));
    g.deep.stone_mix = vec![StoneMix::new(13, 0.3, 24.0, -120, -30), StoneMix::new(49, 0.05, 16.0, -128, -100)];
    g.deep.floor_thickness = 3;
    g.deep.ceiling_depth = 0;
    cfg
}

#[test]
fn builder_fields_round_trip_through_files_and_change_the_hash() {
    let cfg = builder_config();
    assert!(cfg.validate().is_empty(), "{:?}", cfg.validate());
    assert_ne!(cfg.content_hash(), VANILLA_HASH);
    let back = WorldgenConfig::from_json_str(&cfg.pretty_json()).unwrap();
    assert_eq!(back, cfg);
    assert_eq!(back.content_hash(), cfg.content_hash());
    // each F6 field moves the hash
    let mut seen = std::collections::BTreeSet::new();
    seen.insert(cfg.content_hash());
    let edits: [&dyn Fn(&mut GenConfig); 7] = [
        &|g| g.carvers.liquid = Fill::Air,
        &|g| g.carvers.caves.size = 1.6,
        &|g| g.carvers.extra[0].size += 1.0,
        &|g| g.carvers.extra[1].biomes = vec![3],
        &|g| g.deep.carvers.extra[1].frequency = 2.0,
        &|g| g.deep.stone_mix[0].fraction = 0.31,
        &|g| g.deep.stone_mix.clear(),
    ];
    for e in edits {
        let mut c = cfg.clone();
        e(&mut c.gen);
        assert!(seen.insert(c.content_hash()), "an edit left the hash alone");
    }
}

#[test]
fn the_validator_names_the_out_of_range_values() {
    let issue = |edit: &dyn Fn(&mut GenConfig)| {
        let mut c = builder_config();
        edit(&mut c.gen);
        c.validate().into_iter().map(|i| format!("{}: {}", i.path, i.message)).collect::<Vec<_>>().join(" | ")
    };
    assert!(issue(&|g| g.carvers.caves.size = 0.1).contains("carvers.caves.size: must be between 0.25 and 3"));
    assert!(issue(&|g| g.deep.carvers.ravines.size = 4.0).contains("deep.carvers.ravines.size"));
    assert!(issue(&|g| g.carvers.extra[0].size = 100.0).contains("carvers.extra[0].size"));
    assert!(issue(&|g| g.carvers.extra[0].frequency = f64::NAN).contains("carvers.extra[0].frequency"));
    assert!(issue(&|g| g.carvers.extra[0].min_y = 0).contains("carvers.extra[0].min_y"));
    assert!(issue(&|g| g.carvers.extra[0].max_y = 600).contains("carvers.extra[0].max_y"));
    assert!(issue(&|g| {
        g.carvers.extra[0].min_y = 90;
        g.carvers.extra[0].max_y = 20;
    })
    .contains("must not be above"));
    assert!(issue(&|g| g.deep.carvers.extra[0].max_y = 127).contains("deep.carvers.extra[0].max_y"), "the deep column has 128 rows, the top row is bedrock");
    assert!(issue(&|g| g.carvers.extra[1].biomes = vec![99]).contains("carvers.extra[1].biomes[0]: unknown biome id 99"));
    assert!(issue(&|g| g.deep.stone_mix[0].block = 0).contains("deep.stone_mix[0].block"));
    assert!(issue(&|g| g.deep.stone_mix[0].block = 213).contains("deep.stone_mix[0].block"), "id 213 (the lectern) is no registered block");
    assert!(!issue(&|g| g.deep.stone_mix[0].block = 200).contains("stone_mix[0].block"), "the backport stonecutter (200) is placeable");
    assert!(!issue(&|g| g.deep.stone_mix[0].block = 155).contains("stone_mix[0].block"), "1.6.4 quartz block (155) is placeable");
    assert!(issue(&|g| g.deep.stone_mix[0].fraction = 1.5).contains("deep.stone_mix[0].fraction"));
    assert!(issue(&|g| g.deep.stone_mix[0].scale = 4.0).contains("deep.stone_mix[0].scale"));
    assert!(issue(&|g| g.deep.stone_mix[0].max_y = 5).contains("deep.stone_mix[0].max_y"));
    assert!(issue(&|g| g.deep.stone_mix[0].min_y = -20).contains("must not be above"));
    assert!(issue(&|g| g.deep.stone_mix = vec![StoneMix::new(13, 0.1, 32.0, -100, -50); 9]).contains("deep.stone_mix: at most 8"));
    assert!(issue(&|g| g.carvers.extra = vec![ExtraCarver::new(ExtraKind::Caverns, false); 13]).contains("carvers.extra: at most 12"));
    assert_eq!(issue(&|_| {}), "");
}

#[test]
fn a_text_file_with_the_new_keys_loads_and_unknown_kinds_are_refused() {
    let text = r#"{"format": 1, "carvers": {"liquid": "water", "extra": [
        {"kind": "noise_caves", "enabled": true, "frequency": 2, "size": 2.5, "min_y": 10, "max_y": 60}
    ]}, "deep": {"stone_mix": [{"block": 13, "fraction": 0.2, "scale": 32, "min_y": -100, "max_y": -20}]}}"#;
    let cfg = WorldgenConfig::from_json_str(text).unwrap();
    assert_eq!(cfg.gen.carvers.liquid, Fill::Water);
    assert_eq!(cfg.gen.carvers.extra[0].kind, ExtraKind::NoiseCaves);
    assert_eq!(cfg.gen.carvers.extra[0].fill, Fill::Air, "the fill defaults to none");
    assert!(cfg.gen.carvers.extra[0].biomes.is_empty());
    assert_eq!(cfg.gen.deep.stone_mix.len(), 1);
    assert!(cfg.validate().is_empty(), "{:?}", cfg.validate());
    let bad = text.replace("noise_caves", "tornado");
    assert!(WorldgenConfig::from_json_str(&bad).is_err());
    let unknown = text.replace("\"frequency\": 2", "\"frequency\": 2, \"colour\": 3");
    assert!(WorldgenConfig::from_json_str(&unknown).is_err());
}

#[test]
fn every_preset_validates_on_both_sides() {
    for p in CAVE_PRESETS {
        let mut c = WorldgenConfig::vanilla();
        if !p.deep_only {
            c.gen.carvers = apply_cave_preset(&c.gen.carvers, p.id, false).unwrap();
        }
        c.gen.deep.carvers = apply_cave_preset(&c.gen.deep.carvers, p.id, true).unwrap();
        assert!(c.validate().is_empty(), "{}: {:?}", p.id, c.validate());
        assert_eq!(c.content_hash() == VANILLA_HASH, p.id == "vanilla", "{}", p.id);
        if p.deep_only {
            assert!(apply_cave_preset(&CarverConfig::default(), p.id, false).is_none());
        }
    }
}

#[test]
fn a_pack_carries_the_cave_builder_fields_and_remaps_their_biomes() {
    let mut cfg = preset("tall-mountains").unwrap();
    cfg.gen.carvers = apply_cave_preset(&cfg.gen.carvers, "big-caverns", false).unwrap();
    // an extra carver limited to the band biome frozen_peaks (pack id 41)
    cfg.gen.carvers.extra.push(ExtraCarver { biomes: vec![3, 41], fill: Fill::Water, fill_level: 30, ..ExtraCarver::new(ExtraKind::Shafts, false) });
    cfg.gen.carvers.caves.size = 1.4;
    cfg.gen.carvers.liquid = Fill::Water;
    cfg.gen.deep.carvers = apply_cave_preset(&cfg.gen.deep.carvers, "long-tunnels", true).unwrap();
    cfg.gen.deep.stone_mix = vec![StoneMix::new(13, 0.25, 24.0, -110, -20)];
    assert!(cfg.validate().is_empty(), "{:?}", cfg.validate());
    let meta = pack::PackMeta { name: "Caves".into(), author: "A".into(), description: String::new() };
    let pack = pack::read_pack(&pack::write_pack(&cfg, &meta, "test", None).unwrap()).unwrap();
    assert_eq!(pack.config, cfg, "the pack holds the cave builder fields");
    assert_eq!(pack.config.content_hash(), cfg.content_hash());
    // the world has frozen_peaks at 40: the biome list follows (3 is a vanilla id and stays)
    let mut world = BiomeRegistry::vanilla();
    world.ensure("frozen_peaks", 40).unwrap();
    world.ensure("something", 41).unwrap();
    let plan = pack::plan_import(&pack, &world).unwrap();
    assert_eq!(plan.config.gen.carvers.extra.last().unwrap().biomes, vec![3, 40]);
    assert_eq!(plan.config.gen.deep.stone_mix, cfg.gen.deep.stone_mix);
    assert!(plan.config.validate().is_empty(), "{:?}", plan.config.validate());
    // the summary against a vanilla world mentions them
    let lines = pack::describe_changes(&WorldgenConfig::vanilla(), &cfg);
    assert!(lines.iter().any(|l| l.contains("carvers.extra")), "{lines:?}");
}
