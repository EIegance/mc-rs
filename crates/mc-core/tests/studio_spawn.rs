//! Studio audit (slice A): the player spawn search accepts the config's custom land biomes, and a config without any searches exactly vanilla's list.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::biome_source::{BiomeSource, SPAWN_BIOMES};
use mc_core::world::{ChunkSource, World};
use mc_jvm::JavaRandom;
use mc_worldgen_config::{BandBiome, BiomeColors, BiomeKind, GenConfig};
use std::sync::Arc;

const SEED: i64 = 20261117;
const MEADOW: i32 = 40;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

fn custom(id: i32, kind: BiomeKind) -> BandBiome {
    let mut b = BandBiome::frozen_peaks();
    b.name = format!("custom_{id}");
    b.id = id;
    b.title = format!("Custom {id}");
    b.kind = kind;
    b.decorator.biome = id;
    b.decorator.kind = kind;
    b.snowy = false;
    b.temperature = 0.7;
    b.colors = BiomeColors::new(0x33CC99, 0x22AA77, 0x3F76E4, 0x78A7FF);
    b.base_height = Some(0.1);
    b.height_variation = Some(0.3);
    b
}

fn spawn_list(cfg: GenConfig) -> Vec<i32> {
    ChunkSource::with_config(SEED, WorldGeneratorType::Default, false, Arc::new(cfg)).generator.spawn_biomes()
}

#[test]
fn an_unmodified_config_searches_vanillas_seven_biomes() {
    assert_eq!(spawn_list(GenConfig::default()), SPAWN_BIOMES.to_vec());
    assert_eq!(SPAWN_BIOMES, [4, 1, 5, 19, 18, 21, 22]);
}

#[test]
fn custom_land_biomes_join_the_search_but_ocean_and_river_classes_do_not() {
    let mut cfg = GenConfig::default();
    cfg.band_biomes.push(custom(40, BiomeKind::StoneBeach));
    cfg.band_biomes.push(custom(41, BiomeKind::Ocean));
    cfg.band_biomes.push(custom(42, BiomeKind::River));
    cfg.band_biomes.push(custom(43, BiomeKind::Desert));
    let mut want = SPAWN_BIOMES.to_vec();
    want.extend([40, 43]);
    assert_eq!(spawn_list(cfg), want);
}

#[test]
fn the_spawn_is_found_in_a_world_of_only_custom_land() {
    big(|| {
        let mut cfg = GenConfig::default();
        cfg.band_biomes.push(custom(MEADOW, BiomeKind::StoneBeach));
        // every land cell of the climate table is the custom biome, so vanilla's list matches nothing
        cfg.layers.biome_table = vec![(MEADOW, 1.0)];
        assert!(mc_worldgen_config::validate(&cfg).is_empty(), "{:?}", mc_worldgen_config::validate(&cfg));
        let list = spawn_list(cfg.clone());
        assert!(list.contains(&MEADOW));
        let mut src = BiomeSource::with_gen_config(SEED, &cfg);
        let with_custom = src.find_biome(0, 0, 256, &list, &JavaRandom::new(SEED));
        let vanilla_only = src.find_biome(0, 0, 256, &SPAWN_BIOMES, &JavaRandom::new(SEED));
        let (x, z) = with_custom.expect("the custom biome is a spawn biome");
        assert_eq!(src.get_noise_biomes(x >> 2, z >> 2, 1, 1), vec![MEADOW], "the spawn cell is custom land");
        assert!(vanilla_only.is_none() || vanilla_only != with_custom);
        // and the server's search runs (a world made of the biome still gets a spawn point)
        let mut w = World::new(true);
        w.source = Some(Box::new(ChunkSource::with_config(SEED, WorldGeneratorType::Default, false, Arc::new(cfg))));
        w.seed_unpinned(SEED);
        let (_, y, _) = mc_core::server::init_spawn_point(&mut w, SEED);
        assert_eq!(y, 64);
    });
}
