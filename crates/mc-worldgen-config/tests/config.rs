//! Round trips, hash stability, loading (base completion, unknown keys), validation, migration and presets.

use std::collections::BTreeSet;

use mc_worldgen_config::*;
use serde_json::{json, Value};

/// The hash of the vanilla preset, pinned: it must not change between runs, platforms or refactors. If it changes,
/// the canonical format or the vanilla numbers changed, and every stored version stamp is affected.
const VANILLA_HASH: &str = "15e51225ee32624c";

fn roundtrip(c: &WorldgenConfig) -> WorldgenConfig {
    WorldgenConfig::from_json_str(&c.canonical_json()).expect("canonical json loads")
}

#[test]
fn vanilla_preset_is_the_default_config() {
    let p = preset("vanilla").unwrap();
    assert_eq!(p.gen, GenConfig::default());
    assert_eq!(p, WorldgenConfig::vanilla());
    assert!(p.validate().is_empty(), "{:?}", p.validate());
}

#[test]
fn vanilla_roundtrips_to_the_identical_config_and_hash() {
    let v = WorldgenConfig::vanilla();
    let back = roundtrip(&v);
    assert_eq!(back, v);
    assert_eq!(back.gen, GenConfig::default());
    assert_eq!(back.content_hash_full(), v.content_hash_full());
    assert_eq!(back.canonical_json(), v.canonical_json());
    // The indented form is the same document.
    let pretty = WorldgenConfig::from_json_str(&v.pretty_json()).unwrap();
    assert_eq!(pretty, v);
    assert_eq!(pretty.canonical_json(), v.canonical_json());
}

#[test]
fn vanilla_hash_is_pinned() {
    let v = WorldgenConfig::vanilla();
    assert_eq!(v.content_hash(), VANILLA_HASH, "full: {}", v.content_hash_full());
    assert_eq!(v.content_hash().len(), 16);
    assert_eq!(v.version_file_name(3), format!("0003-{VANILLA_HASH}.json"));
}

#[test]
fn every_preset_roundtrips_validates_and_hashes_apart() {
    let mut hashes = BTreeSet::new();
    let mut seen = 0;
    for info in PRESETS {
        let p = preset(info.id).unwrap_or_else(|| panic!("preset {}", info.id));
        assert_eq!(p.name, info.id);
        assert!(p.validate().is_empty(), "{}: {:?}", info.id, p.validate());
        assert_eq!(roundtrip(&p), p, "{}", info.id);
        assert_eq!(WorldgenConfig::load(&p.pretty_json()).unwrap(), p, "{}", info.id);
        hashes.insert(p.content_hash_full());
        seen += 1;
    }
    assert_eq!(hashes.len(), seen, "every preset generates differently");
    assert_eq!(preset_ids().next(), Some("vanilla"));
    assert!(preset("nope").is_none());
}

#[test]
fn presets_change_what_they_say() {
    let v = GenConfig::default();
    assert_eq!(preset("vanilla-large-biomes").unwrap().gen.layers.zoom_count, 6);
    let m = preset("more-mountains").unwrap().gen;
    assert_eq!(m.layers.biome_table.iter().find(|b| b.0 == biome::EXTREME_HILLS).unwrap().1, 4.0);
    assert_eq!(m.layers.biome_table.iter().filter(|b| b.1 == 1.0).count(), 6);
    let d = preset("rare-diamonds").unwrap().gen;
    let diamond = d.ores.iter().find(|o| o.block == 56).unwrap();
    assert_eq!((diamond.size, diamond.max_y), (4, 12));
    assert_eq!(d.ores.len(), v.ores.len());
    assert_eq!(preset("wild-caves").unwrap().gen.carvers.caves.rarity, 3.0);
}

/// The tall-terrain numbers (WG-D7): their defaults are what every older document implies, so a config that holds them hashes as before
/// (the pinned vanilla hash above); a tall one hashes apart, round-trips, loads from a short file and is validated.
#[test]
fn tall_terrain_numbers_keep_old_hashes_and_validate() {
    let v = WorldgenConfig::vanilla();
    assert_eq!((v.gen.terrain.max_height, v.gen.terrain.height_scale, v.gen.surface.snow_line), (128, 1.0, 0));
    assert!(!v.hash_input().contains("max_height") && v.canonical_json().contains("\"max_height\":128"));

    let tall = preset("tall-mountains-classic").unwrap();
    assert_eq!(tall.gen.terrain.max_height, 512);
    assert!(tall.gen.terrain.height_scale > 1.0 && tall.gen.surface.snow_line > 256);
    assert_ne!(tall.content_hash(), v.content_hash());
    assert_eq!(roundtrip(&tall), tall);

    // a short file with only the new key completes from the base
    let c = WorldgenConfig::load(r#"{"format":1,"terrain":{"max_height":384,"height_scale":2.5},"surface":{"snow_line":300}}"#).unwrap();
    assert_eq!((c.gen.terrain.max_height, c.gen.terrain.height_scale, c.gen.surface.snow_line), (384, 2.5, 300));
    assert_eq!(c.gen.terrain.sea_level, 63);

    // the ranges
    let bad = |edit: &dyn Fn(&mut GenConfig)| {
        let mut c = WorldgenConfig::vanilla();
        edit(&mut c.gen);
        c.validate().iter().map(|i| i.path.clone()).collect::<Vec<_>>()
    };
    assert!(bad(&|g| g.terrain.max_height = 512).is_empty());
    assert_eq!(bad(&|g| g.terrain.max_height = 100), ["terrain.max_height"]);
    assert_eq!(bad(&|g| g.terrain.max_height = 520), ["terrain.max_height"]);
    assert_eq!(bad(&|g| g.terrain.max_height = 136), ["terrain.max_height"]);
    assert_eq!(bad(&|g| g.terrain.height_scale = 0.0), ["terrain.height_scale"]);
    assert_eq!(bad(&|g| g.terrain.height_scale = 20.0), ["terrain.height_scale"]);
    assert_eq!(bad(&|g| g.surface.snow_line = 512), ["surface.snow_line"]);
    assert!(bad(&|g| g.carvers.max_y = 440).is_empty() && bad(&|g| g.carvers.caves.y_span = 512).is_empty());
}

/// The deep section (WG-D8): the default one is left out of the hash (older configs and stamps keep their names), any change hashes apart,
/// a short file completes from the default, and the ranges are checked.
#[test]
fn the_deep_section_keeps_old_hashes_validates_and_round_trips() {
    let v = WorldgenConfig::vanilla();
    assert!(!v.hash_input().contains("\"deep\"") && v.canonical_json().contains("\"deep\":{"));
    assert_eq!(v.content_hash(), WorldgenConfig::load(&v.pretty_json()).unwrap().content_hash());
    let mut c = WorldgenConfig::vanilla();
    c.gen.deep.ceiling_depth = 3;
    assert_ne!(c.content_hash(), v.content_hash());
    assert_eq!(roundtrip(&c), c);
    // a file without a deep key is the default; a short one completes
    assert_eq!(WorldgenConfig::load(r#"{"format":1}"#).unwrap().gen.deep, DeepConfig::default());
    let s = WorldgenConfig::load(r#"{"format":1,"deep":{"floor_thickness":2,"carvers":{"lava_level":40}}}"#).unwrap();
    assert_eq!((s.gen.deep.floor_thickness, s.gen.deep.carvers.lava_level, s.gen.deep.carvers.range), (2, 40, 6));
    assert!(WorldgenConfig::load(r#"{"format":1,"deep":{"nope":1}}"#).is_err(), "an unknown key is refused");

    let bad = |edit: &dyn Fn(&mut GenConfig)| {
        let mut c = WorldgenConfig::vanilla();
        edit(&mut c.gen);
        c.validate().iter().map(|i| i.path.clone()).collect::<Vec<_>>()
    };
    assert!(bad(&|_| {}).is_empty());
    assert_eq!(bad(&|g| g.deep.ceiling_depth = 4), ["deep.ceiling_depth"]);
    assert_eq!(bad(&|g| g.deep.ceiling_depth = -1), ["deep.ceiling_depth"]);
    assert_eq!(bad(&|g| g.deep.ceiling_scale = 0.5), ["deep.ceiling_scale"]);
    assert_eq!(bad(&|g| g.deep.floor_thickness = 0), ["deep.floor_thickness"]);
    assert_eq!(bad(&|g| g.deep.carvers.lava_level = 128), ["deep.carvers.lava_level"]);
    assert_eq!(bad(&|g| g.deep.carvers.caves.rarity = 0.0), ["deep.carvers.caves.rarity"]);
    assert_eq!(bad(&|g| g.deep.carvers.range = 1), ["deep.carvers.range"]);
    assert_eq!(bad(&|g| g.deep.lava_lake_chance = -1.0), ["deep.lava_lake_chance"]);
    assert_eq!(bad(&|g| g.deep.lava_lake_max_y = 0), ["deep.lava_lake_max_y"]);
    assert_eq!(bad(&|g| g.deep.lava_lake_radius = 1), ["deep.lava_lake_radius"]);
    assert_eq!(bad(&|g| g.deep.ores[0].size = 65), ["deep.ores[0].size"]);
    assert_eq!(bad(&|g| g.deep.ores[0].block = 0), ["deep.ores[0].block"]);
    assert_eq!(bad(&|g| g.deep.ores[1].max_y = 5), ["deep.ores[1]"], "a deep ore stays under y 0");
    assert_eq!(bad(&|g| g.deep.ores[1].min_y = -129), ["deep.ores[1]"]);
    assert!(bad(&|g| g.deep.ores.clear()).is_empty() && bad(&|g| g.deep.lava_lake_chance = 0.0).is_empty());
}

#[test]
fn name_and_base_do_not_change_the_hash() {
    let mut a = WorldgenConfig::vanilla();
    let h = a.content_hash();
    a.name = "my world".into();
    assert_eq!(a.content_hash(), h);
    a.base = BaseKind::VanillaLargeBiomes; // same numbers, other provenance
    assert_eq!(a.content_hash(), h);
    a.gen.terrain.sea_level = 62;
    assert_ne!(a.content_hash(), h);
}

#[test]
fn canonical_json_is_sorted_and_floats_are_short() {
    let text = WorldgenConfig::vanilla().canonical_json();
    // Top-level keys come out in byte order (the document starts with `base` and the empty band lists of WG-E1, ends with `terrain`).
    assert!(text.starts_with("{\"band_biomes\":[],\"bands\":[],\"base\":\"vanilla-default\",\"biome_extras\":{"), "{}", &text[..80]);
    assert!(text.contains("},\"terrain\":{") && text.ends_with('}'));
    let (i_carvers, i_decor, i_ores) = (text.find("\"carvers\":").unwrap(), text.find("\"decorators\":").unwrap(), text.find("\"ores\":").unwrap());
    assert!(i_carvers < i_decor && i_decor < i_ores);
    // f32 fields print in their own shortest form, not as widened f64.
    assert!(text.contains("\"kernel_eps\":0.2"), "{text}");
    assert!(text.contains("\"horizontal_scale\":684.412"));
    assert!(text.contains("\"mineshaft_chance\":0.01"));
    assert!(!text.contains(' ') && !text.contains('\n'), "compact");
}

#[test]
fn f32_fields_roundtrip_bit_exact() {
    // A deterministic sweep of f32 values through the full pipeline (print -> parse -> typed).
    let mut x: u32 = 0x1234_5678;
    for _ in 0..20_000 {
        x = x.wrapping_mul(1664525).wrapping_add(1013904223);
        let f = f32::from_bits(0x3c00_0000 + (x >> 8) % 0x0800_0000); // ~0.0078 .. 2^8
        let mut c = WorldgenConfig::vanilla();
        c.gen.terrain.kernel_base = f;
        c.gen.surface.ice_temperature = f;
        let back = roundtrip(&c);
        assert_eq!(back.gen.terrain.kernel_base.to_bits(), f.to_bits(), "{f}");
        assert_eq!(back.gen.surface.ice_temperature.to_bits(), f.to_bits(), "{f}");
    }
    for f in [0.0f64, 684.412, 1e-7, 123456789.125, f64::MIN_POSITIVE, 1e21, 0.1 + 0.2] {
        let mut c = WorldgenConfig::vanilla();
        c.gen.terrain.horizontal_scale = f;
        assert_eq!(roundtrip(&c).gen.terrain.horizontal_scale.to_bits(), f.to_bits(), "{f}");
    }
}

#[test]
fn negative_zero_hashes_like_zero() {
    let mut a = WorldgenConfig::vanilla();
    let mut b = WorldgenConfig::vanilla();
    a.gen.terrain.top_value = 0.0;
    b.gen.terrain.top_value = -0.0;
    assert_eq!(a.content_hash(), b.content_hash());
}

#[test]
fn modified_config_roundtrips() {
    let mut c = preset("more-mountains").unwrap();
    c.name = "mine".into();
    c.gen.terrain.sea_level = 70;
    c.gen.ores.push(OreSpec { block: 129, size: 5, count: 3.0, min_y: 0, max_y: 30, dist: OreDist::Triangular, curve: None, exposure: None });
    c.gen.decorators[4].tree_attempts = 33.0;
    c.gen.structures.stronghold = false;
    assert_eq!(roundtrip(&c), c);
    assert_eq!(roundtrip(&c).content_hash(), c.content_hash());
}

#[test]
fn a_three_line_file_is_a_valid_config() {
    let c = WorldgenConfig::load(r#"{"format":1,"terrain":{"sea_level":70}}"#).unwrap();
    assert_eq!(c.name, "custom");
    assert_eq!(c.base, BaseKind::VanillaDefault);
    let mut expect = GenConfig::default();
    expect.terrain.sea_level = 70;
    assert_eq!(c.gen, expect);
}

#[test]
fn the_base_picks_the_missing_values() {
    let c = WorldgenConfig::load(r#"{"format":1,"base":"vanilla-large-biomes","name":"big"}"#).unwrap();
    assert_eq!(c.gen, GenConfig::vanilla(BaseKind::VanillaLargeBiomes));
    assert_eq!(c.gen.layers.zoom_count, 6);
    let e = WorldgenConfig::load(r#"{"format":1,"base":"modern"}"#).unwrap_err();
    assert!(e.to_string().contains("unknown base \"modern\"") && e.to_string().contains("vanilla-default"), "{e}");
}

#[test]
fn decorators_merge_by_biome() {
    let c = WorldgenConfig::load(r#"{"format":1,"decorators":[{"biome":4,"tree_attempts":30}]}"#).unwrap();
    assert_eq!(c.gen.decorators.len(), 23);
    assert_eq!(c.gen.decorator(4).tree_attempts, 30.0);
    assert_eq!(c.gen.decorator(4).grass_attempts, 2.0, "other fields stay");
    assert_eq!(c.gen.decorator(5), GenConfig::default().decorator(5));
}

#[test]
fn lists_replace_instead_of_merging() {
    let c = WorldgenConfig::load(r#"{"format":1,"layers":{"biome_table":[[1,1],[2,3]]}}"#).unwrap();
    assert_eq!(c.gen.layers.biome_table, vec![(1, 1.0), (2, 3.0)]);
    assert_eq!(c.gen.layers.zoom_count, 4);
}

#[test]
fn bad_files_give_readable_errors() {
    let err = |s: &str| WorldgenConfig::load(s).unwrap_err().to_string();
    assert!(err("{").contains("not valid JSON"));
    assert!(err("[]").contains("must be a JSON object"));
    assert!(err("{}").contains("format: missing"));
    assert!(err(r#"{"format":"1"}"#).contains("format: must be a whole number"));
    let e = err(r#"{"format":1,"terain":{}}"#);
    assert!(e.contains("terain"), "{e}");
    let e = err(r#"{"format":1,"terrain":{"sea_levl":5}}"#);
    assert!(e.contains("sea_levl"), "{e}");
    let e = err(r#"{"format":1,"terrain":5}"#);
    assert!(e.contains("terrain: must be an object"), "{e}");
    let e = err(r#"{"format":1,"terrain":{"sea_level":"high"}}"#);
    assert!(e.contains("sea_level") || e.contains("invalid type"), "{e}");
    let e = err(r#"{"format":1,"name":5}"#);
    assert!(e.contains("name: must be a string"), "{e}");
}

#[test]
fn newer_and_too_old_formats_are_refused() {
    let e = WorldgenConfig::load(r#"{"format":4}"#).unwrap_err().to_string();
    assert!(e.contains("newer version") && e.contains("up to format 3"), "{e}");
    let e = WorldgenConfig::load(r#"{"format":0}"#).unwrap_err().to_string();
    assert!(e.contains("too old"), "{e}");
}

#[test]
fn the_real_migration_table_ends_at_the_current_format() {
    assert_eq!(FIRST_FORMAT as usize + MIGRATIONS.len(), FORMAT_VERSION as usize);
    assert_eq!((FORMAT_VERSION, BASE_FORMAT), (3, 1));
    assert_eq!(WorldgenConfig::vanilla().to_value()["format"], json!(1));
}

/// A fake format 0 that called the sea level `ocean_level` at the top and had no `name`.
fn fake_v0_to_v1(m: &mut serde_json::Map<String, Value>) -> Result<(), String> {
    let level = m.remove("ocean_level").ok_or("ocean_level is missing")?;
    m.insert("terrain".into(), json!({ "sea_level": level }));
    m.insert("name".into(), json!("migrated"));
    Ok(())
}

#[test]
fn migration_mechanism_upgrades_old_formats() {
    // The test table starts at 0 and has one step; FORMAT_VERSION is 1 so it ends at the current format.
    let steps: &[MigrationStep] = &[fake_v0_to_v1];
    let old = json!({"format": 0, "ocean_level": 66});
    let c = WorldgenConfig::from_value_with_migrations(old, 0, steps).unwrap();
    assert_eq!(c.name, "migrated");
    assert_eq!(c.gen.terrain.sea_level, 66);
    assert_eq!(c.gen.layers, GenConfig::default().layers);

    // A current-format file passes through untouched.
    let cur = json!({"format": 1, "terrain": {"sea_level": 61}});
    assert_eq!(WorldgenConfig::from_value_with_migrations(cur, 0, steps).unwrap().gen.terrain.sea_level, 61);

    // A failing step names the version hop.
    let e = WorldgenConfig::from_value_with_migrations(json!({"format": 0}), 0, steps).unwrap_err();
    assert_eq!(e, ConfigError::Migration("format 0 -> 1: ocean_level is missing".into()));
    assert!(e.to_string().contains("could not upgrade"));

    // The result is a current-format document: it saves and reloads with the real loader.
    let c = WorldgenConfig::from_value_with_migrations(json!({"format": 0, "ocean_level": 66}), 0, steps).unwrap();
    assert_eq!(WorldgenConfig::load(&c.canonical_json()).unwrap(), c);
}

#[test]
fn validation_reports_every_problem_with_its_path() {
    let mut c = WorldgenConfig::vanilla();
    c.gen.terrain.sea_level = 300;
    c.gen.terrain.horizontal_scale = f64::NAN;
    c.gen.layers.biome_table = vec![(2, 0.0), (99, 1.0), (2, 1.0), (4, -1.0)];
    c.gen.ores[2].min_y = 90;
    c.gen.ores[2].max_y = 10;
    c.gen.ores[3].size = 0;
    c.name = " ".into();
    let issues = c.validate();
    let paths: Vec<_> = issues.iter().map(|i| i.path.as_str()).collect();
    for p in [
        "name",
        "terrain.sea_level",
        "terrain.horizontal_scale",
        "layers.biome_table[1][0]",
        "layers.biome_table[2][0]",
        "layers.biome_table[3][1]",
        "ores[2].max_y",
        "ores[3].size",
    ] {
        assert!(paths.contains(&p), "missing {p} in {paths:?}");
    }
    let text = issues.iter().map(|i| i.to_string()).collect::<Vec<_>>().join("\n");
    assert!(text.contains("unknown biome id 99"), "{text}");
    assert!(text.contains("max_y must not be below min_y"), "{text}");

    // `load` wraps them in one error with a count.
    let e = WorldgenConfig::load(&{
        let mut ok = WorldgenConfig::vanilla();
        ok.gen.carvers.caves.rarity = 0.0;
        ok.canonical_json()
    })
    .unwrap_err();
    let ConfigError::Invalid(list) = &e else { panic!("{e:?}") };
    assert_eq!(list.len(), 1);
    assert!(e.to_string().starts_with("the config has 1 problem:\n  carvers.caves.rarity:"), "{e}");
}

#[test]
fn validation_covers_the_crashing_ranges() {
    let bad = |edit: &dyn Fn(&mut GenConfig), path: &str| {
        let mut g = GenConfig::default();
        edit(&mut g);
        let issues = validate(&g);
        assert!(issues.iter().any(|i| i.path.starts_with(path)), "{path}: {issues:?}");
    };
    bad(&|g| g.layers.biome_table.iter_mut().for_each(|b| b.1 = 0.0), "layers.biome_table");
    bad(&|g| g.layers.biome_table.clear(), "layers.biome_table");
    bad(&|g| g.layers.island_chance = 0.0, "layers.island_chance");
    bad(&|g| g.surface.bedrock_thickness = 0, "surface.bedrock_thickness");
    bad(&|g| g.terrain.kernel_eps = 0.0, "terrain.kernel_eps");
    bad(&|g| g.terrain.height_div = 0.0, "terrain.height_div");
    bad(&|g| g.terrain.octaves[3] = 0, "terrain.octaves[3]");
    bad(&|g| g.carvers.caves.y_off = 0, "carvers.caves.y_off");
    bad(&|g| g.carvers.range = 0, "carvers.range");
    // WG-B7b: values the exactness fuzz found the generator cannot run
    bad(&|g| g.carvers.range = 1, "carvers.range");
    bad(&|g| g.decoration.sand_size = 2, "decoration.sand_size");
    bad(&|g| g.decoration.clay_size = 0, "decoration.clay_size");
    bad(&|g| g.decoration.gravel_size = 1, "decoration.gravel_size");
    bad(&|g| g.decoration.gravel_block = 160, "decoration.gravel_block");
    bad(&|g| g.ores[0].block = 4000, "ores[0].block");
    bad(&|g| g.decoration.sand_size = 10, "decoration.sand_size");
    bad(&|g| g.decoration.clay_size = 128, "decoration.clay_size");
    bad(&|g| g.decoration.gravel_size = 10, "decoration.gravel_size");
    bad(&|g| g.decorators.truncate(10), "decorators");
    bad(&|g| g.decorators[1].biome = 0, "decorators[1].biome");
    bad(&|g| g.decoration.grass_y = YRange::new(10, 10), "decoration.grass_y");
    bad(&|g| g.decoration.flower_y = YRange::new(0, 300), "decoration.flower_y");
    bad(&|g| g.ores[0].min_y = g.ores[0].max_y, "ores[0]");
    bad(&|g| g.ores[7].max_y = 0, "ores[7].max_y");
    bad(&|g| g.features.lava_lake_off = 0, "features.lava_lake_off");
    bad(&|g| g.structures.village_distance = 8, "structures.village_distance");
    bad(&|g| g.structures.mineshaft_chance = 1.5, "structures.mineshaft_chance");
    bad(&|g| g.structures.stronghold_count = 0, "structures.stronghold_count");
    bad(&|g| g.biome_extras.emerald_extra = 0, "biome_extras.emerald_extra");
    // Ore Y with min == max is fine for the triangular lapis (centre 16, spread 16) but not for a linear ore.
    assert!(validate(&GenConfig::default()).is_empty());
}

#[test]
fn custom_biome_ids_need_the_registry() {
    let mut c = WorldgenConfig::vanilla();
    c.gen.layers.biome_table.push((40, 1.0));
    let mut d = c.gen.decorators[4].clone();
    d.biome = 40;
    c.gen.decorators.push(d);
    assert!(c.validate().iter().any(|i| i.message.contains("unknown biome id 40")));
    let ctx = Context { custom_biomes: BTreeSet::from([40]) };
    assert!(c.validate_with(&ctx).is_empty(), "{:?}", c.validate_with(&ctx));
    assert!(WorldgenConfig::load_with(&c.canonical_json(), &ctx).is_ok());
    assert!(WorldgenConfig::load(&c.canonical_json()).is_err());
}

#[test]
fn nan_is_caught_before_it_can_be_saved() {
    let mut c = WorldgenConfig::vanilla();
    c.gen.terrain.depth_scale = f64::INFINITY;
    assert!(c.canonical_json().contains("null"));
    assert!(c.validate().iter().any(|i| i.path == "terrain.depth_scale"));
}

#[test]
fn hash_is_independent_of_key_order_and_whitespace_in_the_input() {
    let a = WorldgenConfig::load(r#"{"format":1,"terrain":{"sea_level":70,"falloff":10.0}}"#).unwrap();
    let b = WorldgenConfig::load("{\n  \"terrain\": {\"falloff\": 10, \"sea_level\": 70},\n  \"format\": 1\n}").unwrap();
    assert_eq!(a, b);
    assert_eq!(a.content_hash(), b.content_hash());
}

/// WG-DEC: whole numbers keep their integer text (and so the pinned hash); a file may write them as floats; decimals are kept.
#[test]
fn decimal_fields_print_whole_values_as_integers() {
    let v = WorldgenConfig::vanilla();
    let text = v.canonical_json();
    assert!(text.contains("\"rarity\":15,") && text.contains("\"island_chance\":10,") && text.contains("\"biome_table\":[[2,1],"), "{text}");
    assert!(!text.contains("\"rarity\":15.0"));
    assert_eq!(v.content_hash(), VANILLA_HASH);
    // an older or hand-written file with floats for whole values is the same config
    let c = WorldgenConfig::load(r#"{"format":1,"carvers":{"caves":{"rarity":15.0}},"layers":{"island_chance":10.0,"biome_table":[[2,1.0],[4,1.0],[3,1.0],[6,1.0],[1,1.0],[5,1.0],[21,1.0]]}}"#).unwrap();
    assert_eq!(c.content_hash(), VANILLA_HASH);
    // a decimal survives the round trip and changes the hash
    let d = WorldgenConfig::load(r#"{"format":1,"layers":{"biome_table":[[2,0.5],[4,1],[3,1],[6,1],[1,1],[5,1],[21,1]]}}"#).unwrap();
    assert_eq!(d.gen.layers.biome_table[0], (2, 0.5));
    assert!(d.canonical_json().contains("[[2,0.5],[4,1],"));
    assert_ne!(d.content_hash(), VANILLA_HASH);
    assert_eq!(roundtrip(&d), d);
    // validation: decimals in range pass; a nonzero weight below 0.0001 and a chance below 1 are refused
    let mut g = GenConfig::default();
    g.layers.biome_table[0].1 = 0.00001;
    g.carvers.caves.rarity = 0.5;
    g.decorators[4].tree_attempts = 2.5;
    let paths: Vec<_> = validate(&g).into_iter().map(|i| i.path).collect();
    assert_eq!(paths, ["layers.biome_table[0][1]", "carvers.caves.rarity"]);
}

#[test]
fn an_unknown_biome_id_has_the_plains_decorator_instead_of_a_panic() {
    let g = GenConfig::default();
    for id in [23, 255, -1] {
        assert_eq!(g.decorator(id), g.decorator(1), "biome {id}");
    }
}

// ---- per-biome lake chances (biome-lakes) -----------------------------------------------------------------------------------

#[test]
fn lake_chances_accept_zero_as_none_and_refuse_the_rest_of_the_gap() {
    let bad = |edit: &dyn Fn(&mut GenConfig)| {
        let mut c = WorldgenConfig::vanilla();
        edit(&mut c.gen);
        c.validate().iter().map(|i| i.path.clone()).collect::<Vec<_>>()
    };
    assert!(bad(&|g| g.features.water_lake_chance = 0.0).is_empty());
    assert!(bad(&|g| g.features.lava_lake_chance = 0.0).is_empty());
    assert!(bad(&|g| g.features.water_lake_chance = 1.0).is_empty() && bad(&|g| g.features.water_lake_chance = 1_000_000.0).is_empty());
    assert_eq!(bad(&|g| g.features.water_lake_chance = 0.5), ["features.water_lake_chance"]);
    assert_eq!(bad(&|g| g.features.lava_lake_chance = -1.0), ["features.lava_lake_chance"]);
    assert_eq!(bad(&|g| g.features.water_lake_chance = 1_000_001.0), ["features.water_lake_chance"]);
    assert_eq!(bad(&|g| g.features.lava_lake_chance = f64::NAN), ["features.lava_lake_chance"]);
    // per biome
    assert!(bad(&|g| g.decorators[4].water_lake_chance = Some(0.0)).is_empty());
    assert!(bad(&|g| g.decorators[4].lava_lake_chance = Some(1.0)).is_empty());
    assert_eq!(bad(&|g| g.decorators[4].water_lake_chance = Some(0.5)), ["decorators[4].water_lake_chance"]);
    assert_eq!(bad(&|g| g.decorators[2].lava_lake_chance = Some(-3.0)), ["decorators[2].lava_lake_chance"]);
    assert_eq!(bad(&|g| g.decorators[1].water_lake_chance = Some(2_000_000.0)), ["decorators[1].water_lake_chance"]);
}

#[test]
fn per_biome_lake_chances_are_absent_when_unset_and_round_trip_when_set() {
    // an old config (no such keys) loads with both unset, and writes back without them (the pinned vanilla hash is unchanged)
    let v = WorldgenConfig::vanilla();
    assert!(v.gen.decorators.iter().all(|d| d.water_lake_chance.is_none() && d.lava_lake_chance.is_none()));
    assert!(!v.canonical_json().contains("\"water_lake_chance\":null") && !v.canonical_json().contains("\"lava_lake_chance\":null"));
    let mut c = WorldgenConfig::vanilla();
    c.gen.decorators[1].water_lake_chance = Some(0.0);
    c.gen.decorators[1].lava_lake_chance = Some(2.5);
    assert_ne!(c.content_hash(), v.content_hash());
    let back = roundtrip(&c);
    assert_eq!(back, c);
    assert_eq!(back.gen.decorators[1].water_lake_chance, Some(0.0));
    assert_eq!(back.gen.decorators[1].lava_lake_chance, Some(2.5));
    assert_eq!(back.gen.decorators[2].water_lake_chance, None);
    // a whole number is written as an integer, like the other chances
    assert!(c.canonical_json().contains("\"water_lake_chance\":0"));
    // a null is the same as absent (the Studio's "world value")
    let mut doc: Value = serde_json::from_str(&v.canonical_json()).unwrap();
    doc["decorators"][3]["water_lake_chance"] = Value::Null;
    let loaded = WorldgenConfig::load(&doc.to_string()).unwrap();
    assert_eq!(loaded.gen.decorators[3].water_lake_chance, None);
    // a band biome's own decorator takes them too
    let mut doc: Value = serde_json::from_str(&v.canonical_json()).unwrap();
    doc["decorators"][3]["lava_lake_chance"] = json!(5);
    assert_eq!(WorldgenConfig::load(&doc.to_string()).unwrap().gen.decorators[3].lava_lake_chance, Some(5.0));
}

// ---- the lake switches need format 2, so an older build refuses them (compat audit 2026-11-16, item 5) -----------------------

#[test]
fn a_config_with_lakes_switched_off_is_written_in_format_2_and_everything_else_stays_in_format_1() {
    let v = WorldgenConfig::vanilla();
    assert_eq!(v.format(), 1);
    assert_eq!(v.to_value()["format"], json!(1));
    for (what, edit) in [
        ("water 0", (&|g: &mut GenConfig| g.features.water_lake_chance = 0.0) as &dyn Fn(&mut GenConfig)),
        ("lava 0", &|g| g.features.lava_lake_chance = 0.0),
        ("a biome's water chance", &|g| g.decorators[4].water_lake_chance = Some(2.0)),
        ("a biome's lava chance", &|g| g.decorators[4].lava_lake_chance = Some(0.0)),
    ] {
        let mut c = WorldgenConfig::vanilla();
        edit(&mut c.gen);
        assert_eq!(c.format(), 2, "{what}");
        assert_eq!(c.to_value()["format"], json!(2), "{what}");
        assert!(c.canonical_json().contains("\"format\":2"), "{what}");
        assert!(c.pretty_json().contains("\"format\": 2"), "{what}");
        assert!(c.version_file_json().contains("\"format\": 2"), "{what}");
        // this build reads it back
        assert_eq!(roundtrip(&c), c, "{what}");
        assert_eq!(WorldgenConfig::load(&c.pretty_json()).unwrap(), c, "{what}");
        // the hash covers the format: it differs from vanilla's
        assert_ne!(c.content_hash(), v.content_hash());
        // an older build (it reads up to format 1: a table of no steps from format 1) refuses the file as newer
        let e = WorldgenConfig::from_value_with_migrations(c.to_value(), 1, &[]).unwrap_err();
        assert!(matches!(e, ConfigError::Format(_)) && e.to_string().contains("newer version of the game"), "{what}: {e}");
    }
    // a world-wide chance that is not 0 stays in format 1, and an older build reads it
    let mut c = WorldgenConfig::vanilla();
    c.gen.features.water_lake_chance = 2.0;
    assert_eq!(c.format(), 1);
    assert_eq!(WorldgenConfig::from_value_with_migrations(c.to_value(), 1, &[]).unwrap(), c);
    // and a vanilla config is read by the old table too (the format-1 files of existing worlds)
    assert_eq!(WorldgenConfig::from_value_with_migrations(v.to_value(), 1, &[]).unwrap(), v);
    // this build still loads a format-1 file written before the switches existed
    assert_eq!(WorldgenConfig::load(r#"{"format":1}"#).unwrap().gen.features.water_lake_chance, 4.0);
}

// ---- per-biome caves, ravines and surface ruins (Studio audit C): format 3 ---------------------------------------------------

#[test]
fn carve_amounts_accept_zero_to_four_and_refuse_the_rest() {
    let bad = |edit: &dyn Fn(&mut GenConfig)| {
        let mut c = WorldgenConfig::vanilla();
        edit(&mut c.gen);
        c.validate().iter().map(|i| i.path.clone()).collect::<Vec<_>>()
    };
    for v in [0.0, 0.05, 1.0, 2.5, MAX_CARVE_AMOUNT] {
        assert!(bad(&|g| g.decorators[4].cave_amount = Some(v)).is_empty(), "{v}");
        assert!(bad(&|g| g.decorators[4].ravine_amount = Some(v)).is_empty(), "{v}");
    }
    assert_eq!(bad(&|g| g.decorators[4].cave_amount = Some(-0.5)), ["decorators[4].cave_amount"]);
    assert_eq!(bad(&|g| g.decorators[2].ravine_amount = Some(MAX_CARVE_AMOUNT + 0.5)), ["decorators[2].ravine_amount"]);
    assert_eq!(bad(&|g| g.decorators[1].cave_amount = Some(f64::NAN)), ["decorators[1].cave_amount"]);
    assert!(bad(&|g| g.decorators[1].surface_ruins = Some(false)).is_empty());
    // a custom biome's own decorator is checked under its path
    let mut c = WorldgenConfig::vanilla();
    let mut b = BandBiome::deep_caverns();
    b.decorator.cave_amount = Some(9.0);
    c.gen.band_biomes.push(b);
    assert!(c.validate().iter().any(|i| i.path == "band_biomes[0].decorator.cave_amount"), "{:?}", c.validate());
}

#[test]
fn per_biome_carve_and_ruins_keys_are_absent_when_unset_and_round_trip_when_set() {
    // the vanilla config has none of them, and writes none (the pinned hash is unchanged)
    let v = WorldgenConfig::vanilla();
    assert!(v.gen.decorators.iter().all(|d| d.cave_amount.is_none() && d.ravine_amount.is_none() && d.surface_ruins.is_none()));
    let rows = serde_json::to_string(&v.to_value()["decorators"]).unwrap();
    for key in ["cave_amount", "ravine_amount", "surface_ruins"] {
        assert!(!rows.contains(key), "{key}");
    }
    assert_eq!(v.content_hash(), VANILLA_HASH);
    let mut c = WorldgenConfig::vanilla();
    c.gen.decorators[4].cave_amount = Some(0.0);
    c.gen.decorators[4].ravine_amount = Some(2.5);
    c.gen.decorators[2].surface_ruins = Some(true);
    c.gen.decorators[1].surface_ruins = Some(false);
    assert_ne!(c.content_hash(), v.content_hash());
    let back = roundtrip(&c);
    assert_eq!(back, c);
    assert_eq!((back.gen.decorators[4].cave_amount, back.gen.decorators[4].ravine_amount), (Some(0.0), Some(2.5)));
    assert_eq!((back.gen.decorators[2].surface_ruins, back.gen.decorators[1].surface_ruins, back.gen.decorators[3].surface_ruins), (Some(true), Some(false), None));
    assert_eq!(WorldgenConfig::load(&c.pretty_json()).unwrap(), c);
    // a whole number is written as an integer
    assert!(c.canonical_json().contains("\"cave_amount\":0"));
    // a null is the same as absent (the Studio's "world value"); an unknown key next to them is still refused
    let mut doc: Value = serde_json::from_str(&v.canonical_json()).unwrap();
    doc["decorators"][3]["cave_amount"] = Value::Null;
    doc["decorators"][3]["surface_ruins"] = Value::Null;
    let loaded = WorldgenConfig::load(&doc.to_string()).unwrap();
    assert_eq!((loaded.gen.decorators[3].cave_amount, loaded.gen.decorators[3].surface_ruins), (None, None));
    let mut doc: Value = serde_json::from_str(&v.canonical_json()).unwrap();
    doc["decorators"][3]["cave_amounts"] = json!(2);
    assert!(WorldgenConfig::load(&doc.to_string()).is_err(), "unknown keys are refused");
}

#[test]
fn a_config_with_per_biome_caves_or_ruins_is_format_3_and_old_configs_still_load() {
    let v = WorldgenConfig::vanilla();
    for (what, edit) in [
        ("a cave amount", (&|g: &mut GenConfig| g.decorators[4].cave_amount = Some(1.0)) as &dyn Fn(&mut GenConfig)),
        ("a ravine amount", &|g| g.decorators[4].ravine_amount = Some(0.0)),
        ("a ruins switch", &|g| g.decorators[4].surface_ruins = Some(false)),
        ("a custom biome's amount", &|g| {
            let mut b = BandBiome::deep_caverns();
            b.decorator.cave_amount = Some(2.0);
            g.band_biomes.push(b);
        }),
        ("with a lake switch too", &|g| {
            g.features.water_lake_chance = 0.0;
            g.decorators[4].cave_amount = Some(0.5);
        }),
    ] {
        let mut c = WorldgenConfig::vanilla();
        edit(&mut c.gen);
        assert_eq!(c.format(), 3, "{what}");
        assert_eq!(c.to_value()["format"], json!(3), "{what}");
        assert!(c.canonical_json().contains("\"format\":3"), "{what}");
        assert_eq!(roundtrip(&c), c, "{what}");
        // a format-2 build (the table up to the lake switches) refuses the file as newer instead of tripping over an unknown key
        let e = WorldgenConfig::from_value_with_migrations(c.to_value(), FIRST_FORMAT, &MIGRATIONS[..1]).unwrap_err();
        assert!(matches!(e, ConfigError::Format(_)) && e.to_string().contains("newer version of the game"), "{what}: {e}");
    }
    // the lake switches alone stay format 2, everything older format 1
    let mut lakes = WorldgenConfig::vanilla();
    lakes.gen.decorators[4].water_lake_chance = Some(0.0);
    assert_eq!(lakes.format(), 2);
    assert_eq!(v.format(), 1);
    // old configs load with every new key unset: a format-1 and a format-2 file written before audit C
    assert_eq!(WorldgenConfig::load(r#"{"format":1}"#).unwrap().gen, GenConfig::default());
    assert_eq!(WorldgenConfig::load(&lakes.pretty_json()).unwrap(), lakes);
    let old2 = WorldgenConfig::load(r#"{"format":2,"features":{"water_lake_chance":0}}"#).unwrap();
    assert!(old2.gen.decorators.iter().all(|d| d.cave_amount.is_none() && d.ravine_amount.is_none() && d.surface_ruins.is_none()));
    // and a format-2 build reads them as before (they use nothing of format 3)
    assert_eq!(WorldgenConfig::from_value_with_migrations(lakes.to_value(), FIRST_FORMAT, &MIGRATIONS[..1]).unwrap(), lakes);
}
