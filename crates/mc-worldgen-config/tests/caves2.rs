//! WG-CAVES2: more cave types (cheese, noodles, sheets, tubes, rifts, crystal rooms, recipes, fluid zones), surface rules and band biomes. A config
//! without the new keys is the config of before (same value, same hash); the new fields round-trip through files and packs; the validator names what
//! is out of range; the deep presets validate.

use mc_worldgen_config::*;
use serde_json::Value;

const VANILLA_HASH: &str = "15e51225ee32624c";

/// The keys WG-CAVES2 added to an extra carver.
const NEW_KEYS: [&str; 11] = ["pillars", "scale", "spacing", "variant", "shell_block", "shell_thickness", "crystal_block", "crystal_chance", "recipe", "rules", "band_biome"];

fn strip_new_keys(mut v: Value) -> Value {
    fn extras(k: &mut Value) {
        if let Some(list) = k.get_mut("extra").and_then(Value::as_array_mut) {
            for e in list {
                for key in NEW_KEYS {
                    e.as_object_mut().unwrap().remove(key);
                }
            }
        }
    }
    extras(&mut v["carvers"]);
    extras(&mut v["deep"]["carvers"]);
    v
}

#[test]
fn the_old_kinds_keep_their_documents_and_hashes() {
    assert_eq!(WorldgenConfig::vanilla().content_hash(), VANILLA_HASH);
    let mut cfg = WorldgenConfig::vanilla();
    cfg.gen.carvers = apply_cave_preset(&cfg.gen.carvers, "big-caverns", false).unwrap();
    cfg.gen.carvers.extra.push(ExtraCarver::new(ExtraKind::Shafts, false));
    cfg.gen.deep.carvers = apply_cave_preset(&cfg.gen.deep.carvers, "swiss-cheese", true).unwrap();
    cfg.gen.deep.carvers.extra.push(ExtraCarver::new(ExtraKind::NoiseCaves, true));
    let text = cfg.hash_input();
    for key in NEW_KEYS {
        assert!(!text.contains(&format!("\"{key}\"")), "{key} in the hash input of old kinds");
    }
    // a document of before (no new keys) is this very config
    let old = WorldgenConfig::from_value(strip_new_keys(cfg.to_value())).unwrap();
    assert_eq!(old, cfg);
    assert_eq!(old.content_hash(), cfg.content_hash());
    // files always hold the keys
    assert!(cfg.pretty_json().contains("\"band_biome\""));
}

fn new_kinds_config() -> WorldgenConfig {
    let mut cfg = WorldgenConfig::vanilla();
    cfg.name = "caves2".into();
    let g = &mut cfg.gen;
    let mut peaks = BandBiome::frozen_peaks();
    peaks.name = "crystal".into();
    peaks.id = 40;
    peaks.decorator.biome = 40;
    g.band_biomes.push(peaks);
    let mut rule = CaveRule::new(13, CaveFace::Floor, 0.4, 2, 100);
    rule.threshold = 0.3;
    let mut inside = CaveRule::new(30, CaveFace::Ceiling, 0.1, 2, 100);
    inside.inside = true;
    let mut cheese = ExtraCarver::new(ExtraKind::Cheese, true);
    cheese.rules = vec![rule, inside];
    cheese.band_biome = Some(40);
    let mut rift = ExtraCarver::new(ExtraKind::Rifts, true);
    rift.variant = RiftShape::Branching;
    let mut sheets = ExtraCarver::new(ExtraKind::Sheets, true);
    sheets.scale = 80.0;
    sheets.spacing = 20.0;
    g.deep.carvers.extra = vec![
        cheese,
        ExtraCarver::new(ExtraKind::Noodles, true),
        sheets,
        ExtraCarver::new(ExtraKind::Tubes, true),
        rift,
        ExtraCarver::new(ExtraKind::Geode, true),
        ExtraCarver::new(ExtraKind::Recipe, true),
        ExtraCarver::new(ExtraKind::FluidZone, true),
    ];
    g.carvers.extra = vec![ExtraCarver::new(ExtraKind::Recipe, false), ExtraCarver::new(ExtraKind::Geode, false)];
    cfg
}

#[test]
fn the_new_kinds_round_trip_through_files_and_change_the_hash() {
    let cfg = new_kinds_config();
    assert!(cfg.validate().is_empty(), "{:?}", cfg.validate());
    assert_ne!(cfg.content_hash(), VANILLA_HASH);
    let back = WorldgenConfig::from_json_str(&cfg.pretty_json()).unwrap();
    assert_eq!(back, cfg);
    assert_eq!(back.content_hash(), cfg.content_hash());
    // each new option moves the hash
    let mut seen = std::collections::BTreeSet::new();
    seen.insert(cfg.content_hash());
    type Edit = Box<dyn Fn(&mut WorldgenConfig)>;
    let edits: Vec<Edit> = vec![
        Box::new(|c| c.gen.deep.carvers.extra[0].pillars = 0.9),
        Box::new(|c| c.gen.deep.carvers.extra[0].rules[0].chance = 0.9),
        Box::new(|c| c.gen.deep.carvers.extra[0].rules[1].inside = false),
        Box::new(|c| c.gen.deep.carvers.extra[0].band_biome = None),
        Box::new(|c| c.gen.deep.carvers.extra[2].scale = 90.0),
        Box::new(|c| c.gen.deep.carvers.extra[2].spacing = 24.0),
        Box::new(|c| c.gen.deep.carvers.extra[4].variant = RiftShape::Wide),
        Box::new(|c| c.gen.deep.carvers.extra[5].shell_block = 20),
        Box::new(|c| c.gen.deep.carvers.extra[5].shell_thickness = 3.0),
        Box::new(|c| c.gen.deep.carvers.extra[5].crystal_chance = 0.2),
        Box::new(|c| c.gen.deep.carvers.extra[6].recipe[0].threshold = 0.7),
        Box::new(|c| c.gen.deep.carvers.extra[6].recipe[1].op = Combine::Subtract),
        Box::new(|c| c.gen.deep.carvers.extra[6].recipe[0].fade_in = Some(YFade { from: 4, to: 20 })),
    ];
    for (n, edit) in edits.iter().enumerate() {
        let mut c = cfg.clone();
        edit(&mut c);
        assert!(c.validate().is_empty(), "edit {n}: {:?}", c.validate());
        assert!(seen.insert(c.content_hash()), "edit {n} did not change the hash");
    }
}

#[test]
fn the_validator_names_what_is_out_of_range() {
    let paths = |mutate: &dyn Fn(&mut ExtraCarver), kind: ExtraKind| -> Vec<String> {
        let mut cfg = new_kinds_config();
        let mut e = ExtraCarver::new(kind, true);
        mutate(&mut e);
        cfg.gen.deep.carvers.extra = vec![e];
        cfg.validate().into_iter().map(|i| i.path).collect()
    };
    let has = |v: &[String], p: &str| v.iter().any(|x| x == p);
    assert!(has(&paths(&|e| e.shell_block = 0, ExtraKind::Geode), "deep.carvers.extra[0].shell_block"));
    assert!(has(&paths(&|e| e.shell_thickness = 5.0, ExtraKind::Geode), "deep.carvers.extra[0].shell_thickness"));
    assert!(has(&paths(&|e| e.crystal_chance = 1.5, ExtraKind::Geode), "deep.carvers.extra[0].crystal_chance"));
    assert!(has(&paths(&|e| e.recipe.clear(), ExtraKind::Recipe), "deep.carvers.extra[0].recipe"));
    assert!(has(&paths(&|e| e.recipe = vec![NoiseLayer::blobs(20.0, 0.5); 7], ExtraKind::Recipe), "deep.carvers.extra[0].recipe"));
    assert!(has(&paths(&|e| e.recipe[0].scale[1] = 2.0, ExtraKind::Recipe), "deep.carvers.extra[0].recipe[0].scale[1]"));
    assert!(has(&paths(&|e| e.recipe[0].octaves = 5, ExtraKind::Recipe), "deep.carvers.extra[0].recipe[0].octaves"));
    assert!(has(&paths(&|e| e.recipe[0].gain = 0.0, ExtraKind::Recipe), "deep.carvers.extra[0].recipe[0].gain"));
    assert!(has(&paths(&|e| e.recipe[0].warp = 100.0, ExtraKind::Recipe), "deep.carvers.extra[0].recipe[0].warp"));
    assert!(has(&paths(&|e| e.recipe[0].fade_in = Some(YFade { from: 20, to: 20 }), ExtraKind::Recipe), "deep.carvers.extra[0].recipe[0].fade_in"));
    assert!(has(&paths(&|e| e.fill = Fill::Air, ExtraKind::FluidZone), "deep.carvers.extra[0].fill"));
    assert!(has(&paths(&|e| e.pillars = 2.0, ExtraKind::Cheese), "deep.carvers.extra[0].pillars"));
    assert!(has(&paths(&|e| e.scale = 3.0, ExtraKind::Sheets), "deep.carvers.extra[0].scale"));
    assert!(has(&paths(&|e| e.spacing = 100.0, ExtraKind::Sheets), "deep.carvers.extra[0].spacing"));
    assert!(has(&paths(&|e| e.band_biome = Some(99), ExtraKind::Cheese), "deep.carvers.extra[0].band_biome"));
    let rules = |f: &dyn Fn(&mut CaveRule)| {
        paths(
            &|e| {
                let mut r = CaveRule::new(13, CaveFace::Floor, 0.5, 2, 90);
                f(&mut r);
                e.rules = vec![r];
            },
            ExtraKind::Cheese,
        )
    };
    assert!(has(&rules(&|r| r.block = 0), "deep.carvers.extra[0].rules[0].block"));
    assert!(has(&rules(&|r| r.chance = -0.1), "deep.carvers.extra[0].rules[0].chance"));
    assert!(has(&rules(&|r| r.max_y = 200), "deep.carvers.extra[0].rules[0].max_y"));
    assert!(has(&rules(&|r| r.scale = 1.0), "deep.carvers.extra[0].rules[0].scale"));
    assert!(has(&rules(&|r| r.threshold = 1.5), "deep.carvers.extra[0].rules[0].threshold"));
    assert!(has(&rules(&|r| (r.min_y, r.max_y) = (50, 10)), "deep.carvers.extra[0].rules[0]"));
    assert!(has(&paths(&|e| e.rules = vec![CaveRule::new(13, CaveFace::Floor, 0.5, 2, 90); 9], ExtraKind::Cheese), "deep.carvers.extra[0].rules"));
    // the defaults of every kind are valid on both sides
    for kind in ExtraKind::ALL {
        for deep in [false, true] {
            // (a volcano hollow belongs to the surface carvers only)
            if deep && kind == ExtraKind::Cavity {
                continue;
            }
            let mut cfg = WorldgenConfig::vanilla();
            let list = vec![ExtraCarver::new(kind, deep)];
            if deep {
                cfg.gen.deep.carvers.extra = list;
            } else {
                cfg.gen.carvers.extra = list;
            }
            assert!(cfg.validate().is_empty(), "{kind:?} deep {deep}: {:?}", cfg.validate());
        }
    }
}

#[test]
fn unknown_keys_and_kinds_are_refused() {
    let cfg = new_kinds_config();
    let text = cfg.pretty_json();
    assert!(WorldgenConfig::from_json_str(&text.replace("\"fluid_zone\"", "\"lava_lake\"")).is_err());
    assert!(WorldgenConfig::from_json_str(&text.replace("\"pillars\"", "\"columns\"")).is_err());
    assert!(WorldgenConfig::from_json_str(&text.replace("\"branching\"", "\"forked\"")).is_err());
}

#[test]
fn a_pack_carries_the_new_fields_and_remaps_the_band_biome() {
    let mut cfg = preset("tall-mountains").unwrap();
    let mut e = ExtraCarver::new(ExtraKind::Cheese, false);
    e.band_biome = Some(41);
    e.rules = vec![CaveRule::new(13, CaveFace::Floor, 0.3, 2, 60)];
    cfg.gen.carvers.extra = vec![e, ExtraCarver::new(ExtraKind::Recipe, false)];
    assert!(cfg.validate().is_empty(), "{:?}", cfg.validate());
    let meta = pack::PackMeta { name: "Caves2".into(), author: "A".into(), description: String::new() };
    let pack = pack::read_pack(&pack::write_pack(&cfg, &meta, "test", None).unwrap()).unwrap();
    assert_eq!(pack.config, cfg, "the pack holds the new fields");
    let mut world = BiomeRegistry::vanilla();
    world.ensure("frozen_peaks", 40).unwrap();
    world.ensure("something", 41).unwrap();
    let plan = pack::plan_import(&pack, &world).unwrap();
    assert_eq!(plan.config.gen.carvers.extra[0].band_biome, Some(40));
    assert_eq!(plan.config.gen.carvers.extra[0].rules, cfg.gen.carvers.extra[0].rules);
    assert!(plan.config.validate().is_empty(), "{:?}", plan.config.validate());
}

#[test]
fn the_deep_presets_apply_validate_and_belong_to_the_deep_page() {
    let deep_ids = ["deep-cheese-noodles", "deep-crystal-halls", "deep-lava-lakes"];
    assert_eq!(presets_for(false).count(), 11);
    assert_eq!(presets_for(true).count(), 14);
    let base = DeepConfig::default().carvers;
    let mut seen = Vec::new();
    for id in deep_ids {
        let p = CAVE_PRESETS.iter().find(|p| p.id == id).unwrap();
        assert!(p.deep_only && p.title.starts_with("Deep: "), "{id}");
        assert!(apply_cave_preset(&CarverConfig::default(), id, false).is_none(), "{id} on the surface page");
        let k = apply_cave_preset(&base, id, true).unwrap();
        assert!(!k.extra.is_empty());
        let mut cfg = WorldgenConfig::vanilla();
        cfg.gen.deep.carvers = k.clone();
        assert!(cfg.validate().is_empty(), "{id}: {:?}", cfg.validate());
        assert_eq!(matching_cave_preset(&k, true), Some(id));
        assert_ne!(k, base);
        assert!(!seen.contains(&k), "{id} differs from the other deep presets");
        seen.push(k);
        // (the preset uses the new kinds)
        assert!(cfg.gen.deep.carvers.extra.iter().any(|e| e.kind.clips_to_rows()), "{id}");
    }
}
