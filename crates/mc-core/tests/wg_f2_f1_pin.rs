//! WG-F2: a config with F1 surface biomes and none of the F2 fields generates exactly what it did before the shaping toolkit existed.
//!
//! The pinned hashes were taken from the code of the commit before WG-F2 (cd21d8c9) with this very test file, then the same test was run on the
//! F2 code: they match.

use mc_core::overworld::OverworldGenerator;
use mc_worldgen_config::{BandBiome, BiomeColors, BiomeKind, BiomePlacement, Climate, GenConfig, RareVariant, SubBiomeRule};
use std::sync::Arc;

const SEED: i64 = 20261028;

fn biome(id: i32, name: &str, base: f32, var: f32, top: i32, filler: i32) -> BandBiome {
    let mut b = BandBiome::frozen_peaks();
    b.name = name.into();
    b.id = id;
    b.title = name.replace('_', " ");
    b.kind = BiomeKind::Forest;
    b.temperature = 0.7;
    b.rainfall = 0.8;
    b.snowy = false;
    b.rainy = true;
    b.top_block = top;
    b.filler_block = filler;
    b.colors = BiomeColors { grass: 0x33CC99, foliage: 0x22AA77, water: 0x3F76E4, sky: 0x78A7FF };
    b.decorator.biome = id;
    b.decorator.kind = BiomeKind::Forest;
    b.base_height = Some(base);
    b.height_variation = Some(var);
    b
}

fn f1_config() -> GenConfig {
    let mut c = GenConfig::default();
    c.band_biomes.push(biome(40, "crystal_forest", 0.9, 1.1, 12, 24));
    c.band_biomes.push(biome(41, "volcano_isle", 0.2, 0.5, 2, 2));
    c.band_biomes.push(biome(42, "meadow", 0.15, 0.2, 2, 3));
    c.layers.placements.push(BiomePlacement { biome: 40, climate: Climate::Any, weight: 3.0 });
    c.layers.rare_variants.push(RareVariant { biome: 41, odds: 6.0, parents: vec![0], neighbours: vec![], min_size: 1, shore: Some(16) });
    c.layers.sub_biomes.push(SubBiomeRule { parent: 1, biome: 42, odds: 2.0 });
    assert!(mc_worldgen_config::validate(&c).is_empty());
    c
}

fn fnv(h: &mut u64, bytes: &[u8]) {
    for &b in bytes {
        *h ^= b as u64;
        *h = h.wrapping_mul(0x100000001b3);
    }
}

fn hash_area(cfg: GenConfig, top: i32) -> u64 {
    let mut g = OverworldGenerator::with_config(SEED, Arc::new(cfg));
    g.set_top(top);
    let mut h = 0xcbf29ce484222325u64;
    for cx in -7..7 {
        for cz in -7..7 {
            let raw = g.generate(cx, cz);
            fnv(&mut h, &raw.blocks);
            fnv(&mut h, &raw.biomes);
        }
    }
    h
}

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

#[test]
fn f1_only_configs_generate_as_before() {
    let flat = big(|| hash_area(f1_config(), 256));
    let tall = big(|| {
        let mut c = f1_config();
        c.terrain.max_height = 256;
        c.terrain.height_scale = 1.5;
        hash_area(c, 256)
    });
    println!("PIN flat {flat:016x} tall {tall:016x}");
    assert_eq!(format!("{flat:016x}"), "f7f66c1630dd6b6c", "flat F1 config");
    assert_eq!(format!("{tall:016x}"), "597e943d338c397f", "tall F1 config");
}
