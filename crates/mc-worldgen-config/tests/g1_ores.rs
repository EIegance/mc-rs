//! WG-G1: the ore curve and exposure fields in the config document: absent = the old text and hash, present = round-trip, validation, packs, the balanced deep list.

use mc_worldgen_config::pack::{read_pack, write_pack, PackMeta};
use mc_worldgen_config::{preset, validate, DeepConfig, GenConfig, OreCurvePoint, OreExposure, WorldgenConfig};

const VANILLA_HASH: &str = "15e51225ee32624c";

fn g1_config() -> WorldgenConfig {
    let mut c = WorldgenConfig::vanilla();
    c.name = "g1".into();
    c.gen.ores[6].curve = Some(vec![OreCurvePoint { y: 0, weight: 0.5 }, OreCurvePoint { y: 11, weight: 2.0 }, OreCurvePoint { y: 15, weight: 0.0 }]);
    c.gen.ores[6].exposure = Some(OreExposure { exposed: 1.25, hidden: 0.75, liquids_count: true });
    c.gen.deep.ores = DeepConfig::balanced_ores();
    c
}

#[test]
fn vanilla_and_the_default_deep_config_are_unchanged() {
    assert_eq!(WorldgenConfig::vanilla().content_hash(), VANILLA_HASH);
    let text = WorldgenConfig::vanilla().canonical_json();
    assert!(!text.contains("curve") && !text.contains("exposure"), "absent fields are not written");
    // the default deep list is the old one: no exposure
    assert!(DeepConfig::default().ores.iter().all(|o| o.exposure.is_none() && o.curve.is_none()));
}

#[test]
fn the_g1_fields_round_trip_through_the_document_and_change_the_hash() {
    let c = g1_config();
    let text = c.canonical_json();
    assert!(text.contains("\"curve\"") && text.contains("\"exposure\"") && text.contains("\"liquids_count\":true"));
    let back = WorldgenConfig::load(&text).unwrap();
    assert_eq!(back.gen.ores[6].curve, c.gen.ores[6].curve);
    assert_eq!(back.gen.ores[6].exposure, c.gen.ores[6].exposure);
    assert_eq!(back.content_hash(), c.content_hash());
    assert_ne!(c.content_hash(), VANILLA_HASH);
    assert!(validate(&c.gen).is_empty(), "{:?}", validate(&c.gen));
    // the unwritten defaults: liquids_count false is not written
    let mut d = c.clone();
    d.gen.ores[6].exposure = Some(OreExposure { exposed: 2.0, hidden: 1.0, liquids_count: false });
    assert!(!d.canonical_json().contains("liquids_count"));
}

#[test]
fn a_pack_carries_the_g1_fields() {
    let c = g1_config();
    let bytes = write_pack(&c, &PackMeta { name: "G1".into(), ..PackMeta::default() }, "test", None).unwrap();
    let pack = read_pack(&bytes).unwrap();
    assert_eq!(pack.config.gen.ores[6].curve, c.gen.ores[6].curve);
    assert_eq!(pack.config.gen.ores[6].exposure, c.gen.ores[6].exposure);
    assert_eq!(pack.config.gen.deep.ores, c.gen.deep.ores);
    assert_eq!(pack.config.content_hash(), c.content_hash());
}

#[test]
fn the_balanced_deep_diamonds_match_the_y_11_density_before_the_multipliers() {
    let d = DeepConfig::balanced_ores();
    let deep = d.iter().find(|o| o.block == 56).unwrap();
    let surface = GenConfig::default().ores.into_iter().find(|o| o.block == 56).unwrap();
    let per_layer = |o: &mc_worldgen_config::OreSpec| {
        let (lo, hi) = o.height_span();
        o.size as f64 * o.count / (hi - lo + 1) as f64
    };
    assert!((per_layer(deep) - per_layer(&surface)).abs() < 0.01, "{} vs {}", per_layer(deep), per_layer(&surface));
    let e = deep.exposure.unwrap();
    assert_eq!((e.exposed, e.hidden, e.liquids_count), (1.5, 0.25, false));
    // only the diamonds changed
    let old = DeepConfig::default().ores;
    for (a, b) in d.iter().zip(old.iter()) {
        if a.block != 56 {
            assert_eq!(a, b);
        }
    }
    assert!(validate(&GenConfig { deep: DeepConfig { ores: d, ..DeepConfig::default() }, ..GenConfig::default() }).is_empty());
    // the new deep world preset has them, the plain default config does not
    let tall = preset("tall-mountains").unwrap();
    assert_eq!(tall.gen.deep.ores, DeepConfig::balanced_ores());
}
