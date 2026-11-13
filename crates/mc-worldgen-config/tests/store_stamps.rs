//! A world whose stamp files are gone or damaged is refused, not generated differently.

use mc_worldgen_config::*;

/// A config with one custom biome that scatters one height stamp (a tiny cone).
fn stamped() -> (WorldgenConfig, String) {
    use mc_worldgen_config::stamps::{self, Shape, Stamp, StampRef, StampScatter};
    let side = 16usize;
    let samples: Vec<i16> = (0..side * side).map(|i| (i % 7) as i16 * 10).collect();
    let bytes = Stamp::new(Shape::Height { w: side, h: side, cell: 4, unit: 8, samples }).encode();
    let sha = stamps::register(&bytes).unwrap();
    let mut b = BandBiome::frozen_peaks();
    b.name = "hills_safety".into();
    b.id = 41;
    b.title = "hills safety".into();
    b.kind = BiomeKind::ExtremeHills;
    b.temperature = 0.4;
    b.rainfall = 0.5;
    b.snowy = false;
    b.rainy = true;
    b.top_block = 2;
    b.filler_block = 3;
    b.colors = BiomeColors::new(0x66AA66, 0x449944, 0x3F76E4, 0x78A7FF);
    b.decorator.biome = 41;
    b.decorator.kind = BiomeKind::ExtremeHills;
    b.base_height = Some(0.2);
    b.height_variation = Some(0.2);
    b.stamps = vec![StampScatter { spacing: 64, chance: 1.0, ..StampScatter::new(StampRef { name: "cone".into(), sha: sha.clone() }) }];
    let mut gen = GenConfig::default();
    gen.terrain.max_height = 256;
    gen.band_biomes.push(b);
    gen.layers.placements.push(BiomePlacement { biome: 41, climate: Climate::Any, weight: 8.0 });
    let cfg = WorldgenConfig::new("stamped", BaseKind::VanillaDefault, gen);
    let issues = cfg.validate();
    assert!(issues.is_empty(), "{issues:?}");
    (cfg, sha)
}

#[test]
fn a_world_whose_stamp_file_is_gone_or_damaged_is_refused_with_the_stamp_named() {
    let (cfg, sha) = stamped();
    let dir = tempfile::tempdir().unwrap();
    WorldGenStore::create(dir.path(), &cfg).unwrap();
    let file = dir.path().join("worldgen").join("stamps").join(format!("{sha}.stamp"));
    assert!(file.is_file(), "the store keeps the stamp with the world");
    assert!(WorldGenStore::open(dir.path()).unwrap().is_some());
    let bytes = std::fs::read(&file).unwrap();
    // gone (the library of this process still has it: the folder is what counts, so every process generates the same)
    std::fs::remove_file(&file).unwrap();
    let err = WorldGenStore::open(dir.path()).unwrap_err();
    assert!(err.0.contains("cone") && err.0.contains("missing") && err.0.contains(&sha[..8]), "{err}");
    // damaged
    let mut bad = bytes.clone();
    let last = bad.len() - 1;
    bad[last] ^= 0xFF;
    std::fs::write(&file, &bad).unwrap();
    assert!(WorldGenStore::open(dir.path()).unwrap_err().0.contains("damaged"));
    std::fs::write(&file, &bytes).unwrap();
    assert!(WorldGenStore::open(dir.path()).unwrap().is_some());
}
