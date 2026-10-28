//! WG-F3: the test bed's forced biome is Studio-only state: never in the document, never in its hash.

use mc_worldgen_config::{ForceBiome, GenConfig};

#[test]
fn the_forced_field_is_never_part_of_the_document() {
    let cfg = GenConfig::default();
    let mut bed = cfg.clone();
    bed.layers.test_bed = Some(ForceBiome { biome: 40, cx: 0, cz: 0, radius: 96 });
    assert_eq!(serde_json::to_string(&bed.layers).unwrap(), serde_json::to_string(&cfg.layers).unwrap());
    assert_eq!(serde_json::to_string(&bed).unwrap(), serde_json::to_string(&cfg).unwrap());
    let back: GenConfig = serde_json::from_str(&serde_json::to_string(&bed).unwrap()).unwrap();
    assert!(back.layers.test_bed.is_none(), "a document read back never holds a forced biome");
}

#[test]
fn a_forced_disc_is_judged_on_the_cell_centres() {
    let f = ForceBiome { biome: 1, cx: 0, cz: 0, radius: 10 };
    assert!(f.forces_cell(0, 0), "centre 2,2 is 2.8 blocks away");
    assert!(f.forces_cell(1, 1), "6,6 is 8.5 away");
    assert!(!f.forces_cell(2, 2), "10,10 is 14 away");
    assert!(!ForceBiome { radius: 0, ..f }.forces_cell(0, 0), "a radius of 0 forces nothing");
}
