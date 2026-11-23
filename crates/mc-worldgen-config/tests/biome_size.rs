//! Per-biome sizes (WG-BS): hash neutrality while unused, the file format, validation, pack id remap.

use mc_worldgen_config::*;

fn paths(c: &WorldgenConfig) -> Vec<String> {
    c.validate().iter().map(|i| i.path.clone()).collect()
}

#[test]
fn a_config_without_sizes_hashes_as_before() {
    let v = WorldgenConfig::vanilla();
    // the same pinned hash as before biome sizes existed (tests/f1_surface.rs)
    assert_eq!(v.content_hash(), "15e51225ee32624c");
    assert!(!v.hash_input().contains("biome_sizes"));
    // a file with an empty list, or none, is the same config
    let mut e = v.clone();
    e.gen.layers.biome_sizes = Vec::new();
    assert_eq!(e.content_hash(), v.content_hash());
    for id in preset_ids() {
        assert!(!preset(id).unwrap().hash_input().contains("biome_sizes"), "{id}");
    }
}

#[test]
fn sizes_round_trip_validate_and_change_the_hash() {
    let mut c = WorldgenConfig::vanilla();
    c.gen.layers.biome_sizes = vec![BiomeSize { biome: 2, size: 2.0, share_draw: true }, BiomeSize { biome: 4, size: 0.5, share_draw: true }];
    assert!(c.validate().is_empty(), "{:?}", c.validate());
    assert_ne!(c.content_hash(), WorldgenConfig::vanilla().content_hash());
    let back = WorldgenConfig::from_json_str(&c.canonical_json()).unwrap();
    assert_eq!(back, c);
    assert_eq!(c.gen.layers.size_of(2), 2.0);
    assert_eq!(c.gen.layers.size_of(1), 1.0);
    // a whole size is written as an integer
    assert!(c.hash_input().contains("\"size\":2,"));
}

#[test]
fn bad_sizes_are_named() {
    let bad = |list: Vec<BiomeSize>| {
        let mut c = WorldgenConfig::vanilla();
        c.gen.layers.biome_sizes = list;
        paths(&c)
    };
    assert_eq!(bad(vec![BiomeSize { biome: 2, size: 9.0, share_draw: true }]), ["layers.biome_sizes[0].size"]);
    assert_eq!(bad(vec![BiomeSize { biome: 2, size: 0.0, share_draw: true }]), ["layers.biome_sizes[0].size"]);
    assert_eq!(bad(vec![BiomeSize { biome: 2, size: f64::NAN, share_draw: true }]), ["layers.biome_sizes[0].size"]);
    assert_eq!(bad(vec![BiomeSize { biome: 999, size: 2.0, share_draw: true }]), ["layers.biome_sizes[0].biome"]);
    assert_eq!(bad(vec![BiomeSize { biome: 2, size: 2.0, share_draw: true }, BiomeSize { biome: 2, size: 3.0, share_draw: true }]), ["layers.biome_sizes[1].biome"]);
}
