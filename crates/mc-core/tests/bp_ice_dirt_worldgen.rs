//! BP-15: packed ice (219) and coarse dirt (dirt 3:1) in world generation: a config that names them validates and the generator places them (the surface block, its
//! metadata, the filler); the validator knows both; the ids a config may name are the ones the world can place.

use mc_core::overworld::OverworldGenerator;
use mc_core::world::World;
use mc_worldgen_config::{validate, BandBiome, BiomeColors, BiomeKind, GenConfig, SpawnEntry, SurfaceRule};
use std::sync::Arc;

const SEED: i64 = 20261028;
const BIOME: i32 = 40;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

/// A world that is one custom biome whose surface rule is `rule`.
fn config(rule: SurfaceRule) -> GenConfig {
    let mut b = BandBiome::frozen_peaks();
    b.name = "ice_dirt".into();
    b.id = BIOME;
    b.title = "Ice dirt".into();
    b.kind = BiomeKind::Forest;
    b.temperature = 0.7;
    b.rainfall = 0.8;
    b.snowy = false;
    b.rainy = true;
    b.colors = BiomeColors::new(0x33CC99, 0x22AA77, 0x3F76E4, 0x78A7FF);
    b.decorator.biome = BIOME;
    b.decorator.kind = BiomeKind::Forest;
    b.spawns.creatures = vec![SpawnEntry::new("Pig", 10, 2, 3)];
    b.base_height = Some(0.35);
    b.height_variation = Some(0.2);
    b.surface_rules = vec![rule];
    let mut c = GenConfig::default();
    c.band_biomes.push(b);
    c.layers.biome_table = vec![(BIOME, 1.0)];
    c.layers.placements.clear();
    c
}

fn issues(c: &GenConfig) -> Vec<String> {
    validate(c).into_iter().map(|i| format!("{}: {}", i.path, i.message)).collect()
}

/// The generated chunk's block ids and the metadata plane, from the first of a few chunks near the origin whose first column is the custom biome (land: the
/// rest of the world is the vanilla ocean and land of the seed).
fn chunk(c: GenConfig) -> (Vec<u8>, Option<Box<[u8]>>) {
    big(move || {
        let mut g = OverworldGenerator::with_config(SEED, Arc::new(c));
        for (cx, cz) in [(10, -3), (9, -3), (11, -3), (10, -2), (10, -4), (8, -3), (12, -3)] {
            let raw = g.generate(cx, cz);
            if i32::from(raw.biomes[0]) == BIOME {
                return (raw.blocks, raw.meta);
            }
        }
        panic!("no chunk of the custom biome near the origin");
    })
}

#[test]
fn the_validator_accepts_packed_ice_and_refuses_the_ids_the_world_cannot_place() {
    assert!(mc_worldgen_config::is_generatable_block(219) && mc_worldgen_config::PLACEABLE_BACKPORT_IDS.contains(&219));
    assert!(!mc_worldgen_config::is_generatable_block(213) && !mc_worldgen_config::is_generatable_block(220), "the lectern and a free id");
    // the world places exactly the ids the config may name
    assert!(World::can_place_id(219));
    let ok = config(SurfaceRule::new(219, 219));
    assert_eq!(issues(&ok), Vec::<String>::new());
    let bad = config(SurfaceRule::new(213, 219));
    assert!(issues(&bad).iter().any(|i| i.contains("surface_rules[0]")), "{:?}", issues(&bad));
}

#[test]
fn a_surface_of_packed_ice_over_packed_ice_generates_packed_ice() {
    let (blocks, _) = chunk(config(SurfaceRule::new(219, 219)));
    let ice = blocks.iter().filter(|&&b| b == 219).count();
    let mut hist = std::collections::BTreeMap::new();
    for &b in &blocks {
        *hist.entry(b).or_insert(0usize) += 1;
    }
    assert!(ice > 100, "the surface and its filler are packed ice: {ice} blocks; histogram {hist:?}");
}

#[test]
fn a_surface_rule_names_coarse_dirt_as_dirt_with_metadata_one() {
    let mut rule = SurfaceRule::new(3, 3);
    rule.top_meta = Some(1);
    let c = config(rule);
    assert_eq!(issues(&c), Vec::<String>::new(), "dirt with a metadata is a valid rule");
    let (blocks, meta) = chunk(c);
    let meta = meta.expect("a rule that names a metadata makes the chunk keep it");
    let nibble = |i: usize| (meta[i >> 1] >> ((i & 1) * 4)) & 15;
    let coarse = (0..blocks.len()).filter(|&i| blocks[i] == 3 && nibble(i) == 1).count();
    let plain = (0..blocks.len()).filter(|&i| blocks[i] == 3 && nibble(i) == 0).count();
    assert!(coarse > 100, "a coarse dirt on top of the land columns: {coarse}");
    assert!(plain > 0, "the filler under it is plain dirt: {plain}");
}
