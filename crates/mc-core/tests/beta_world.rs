//! The Beta 1.7.3 terrain mode (WG-BETA-1) inside the 1.6.4 world: the preset, the chunk source that makes its chunks, the population write-back.
//! The generator itself is parity-tested against the b1.7.3 goldens in `src/beta/tests.rs`.

use mc_core::beta::world::{BChunk, BWorld};
use mc_core::beta::BetaGenerator;
use mc_core::biome_layer::WorldGeneratorType;
use mc_core::world::{ChunkSource, World};
use mc_core::worldgen_ext::initial_config;
use mc_jvm::JavaRandom;
use std::sync::Arc;

const SEED: i64 = 424242;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

fn beta_world(seed: i64) -> World {
    let cfg = initial_config("beta-1.7.3", WorldGeneratorType::Default).expect("the preset exists");
    let mut world = World::new(true);
    world.source = Some(Box::new(ChunkSource::with_config(seed, WorldGeneratorType::Default, true, Arc::new(cfg.gen))));
    world.seed_unpinned(seed);
    world
}

#[test]
fn the_preset_is_a_valid_config_with_the_eleven_beta_biomes() {
    let p = mc_worldgen_config::preset("beta-1.7.3").unwrap();
    assert!(p.validate().is_empty(), "{:?}", p.validate());
    assert!(p.gen.beta.is_some());
    let ids: Vec<i32> = p.gen.band_biomes.iter().map(|b| b.id).collect();
    assert_eq!(ids, (40..=50).collect::<Vec<_>>());
    assert!(p.gen.bands.is_empty(), "the beta biomes are column biomes, not bands");
    // it round-trips and is its own hash
    assert_eq!(mc_worldgen_config::WorldgenConfig::load(&p.pretty_json()).unwrap(), p);
    assert_ne!(p.content_hash(), mc_worldgen_config::WorldgenConfig::vanilla().content_hash());
    // the vanilla document is untouched
    let v = mc_worldgen_config::WorldgenConfig::vanilla();
    assert_eq!(v.content_hash(), "15e51225ee32624c");
    assert!(!v.canonical_json().contains("beta"));
}

#[test]
fn a_beta_world_makes_beta_chunks_with_beta_biomes() {
    big(|| {
        let mut world = beta_world(SEED);
        for cx in 0..=1 {
            for cz in 0..=1 {
                world.load_chunk(cx, cz);
            }
        }
        // the raw terrain is the generator's: below the surface everything is stone-like, bedrock at the bottom, nothing above 128
        let gen = BetaGenerator::new(SEED);
        let raw = gen.generate(1, 1);
        let c = world.chunk(1, 1).expect("loaded");
        let mut bedrock = 0;
        for x in 0..16 {
            for z in 0..16 {
                assert!((40..=50).contains(&c.biomes[z << 4 | x]), "biome ids are the beta_* band biomes");
                assert_eq!(c.biomes[z << 4 | x] - 40, raw.biomes[x * 16 + z] as u8);
                if c.get_block(x as i32, 0, z as i32) == 7 {
                    bedrock += 1;
                }
                for y in 128..256 {
                    assert_eq!(c.get_block(x as i32, y, z as i32), 0, "b1.7.3 is 128 tall");
                }
            }
        }
        assert!(bedrock > 100);
        // chunk (0,0) was populated (its +x, +z neighbours are loaded), the other three were not
        assert!(world.chunk(0, 0).unwrap().terrain_populated);
        assert!(!world.chunk(1, 1).unwrap().terrain_populated);
    });
}

/// The write-back is the model's population: the four chunks of the world equal the four chunks of a `BWorld` populated the same way.
#[test]
fn the_population_in_the_world_equals_the_model_population() {
    big(|| {
        for seed in [SEED, 7] {
            let mut world = beta_world(seed);
            let gen = BetaGenerator::new(seed);
            let mut model = BWorld::new(seed);
            let cells = [(0, 0), (1, 0), (0, 1), (1, 1)];
            for &(cx, cz) in &cells {
                world.load_chunk(cx, cz);
                model.add_chunk(cx, cz, BChunk::from_blocks(gen.generate(cx, cz).blocks));
            }
            // (the world seeds the model's `World.random` from the seed and the chunk: chunk (0, 0) gives the seed itself)
            mc_core::beta::populate(&mut model, &gen, &JavaRandom::new(0), 0, 0);
            let mut diff = 0;
            let mut changed = 0;
            for &(cx, cz) in &cells {
                let c = world.chunk(cx, cz).unwrap();
                let m = &model.chunks[&(cx, cz)];
                let raw = gen.generate(cx, cz).blocks;
                for x in 0..16usize {
                    for z in 0..16usize {
                        for y in 0..128usize {
                            let i = x << 11 | z << 7 | y;
                            if c.get_block(x as i32, y as i32, z as i32) != m.blocks[i] as i32 || c.get_metadata(x as i32, y as i32, z as i32) != m.meta[i] as i32 {
                                diff += 1;
                            }
                            if m.blocks[i] != raw[i] {
                                changed += 1;
                            }
                        }
                    }
                }
            }
            assert!(changed > 100, "the population changed something (trees, ores, ...)");
            assert_eq!(diff, 0, "seed {seed}: the world differs from the model in {diff} cells");
        }
    });
}

#[test]
fn a_chunk_without_all_its_neighbours_is_not_populated_and_nothing_panics() {
    big(|| {
        let mut world = beta_world(SEED);
        world.load_chunk(0, 0);
        world.load_chunk(1, 0);
        world.load_chunk(0, 1);
        assert!(!world.chunk(0, 0).unwrap().terrain_populated);
        world.load_chunk(-5, 30);
        assert!(world.chunk(-5, 30).is_some());
    });
}

/// AUDIT-1115 #6: a live pack swap away from a Beta config puts the structures back (the Beta mode has none; the level's flag decides afterwards),
/// and a level that has none never gets them.
#[test]
fn a_live_swap_away_from_beta_resumes_the_structures() {
    let beta = Arc::new(initial_config("beta-1.7.3", WorldGeneratorType::Default).unwrap().gen);
    let vanilla = Arc::new(mc_core::gen_config::GenConfig::vanilla(mc_core::gen_config::BaseKind::VanillaDefault));
    let mut on = ChunkSource::with_config(SEED, WorldGeneratorType::Default, true, beta.clone());
    assert!(!on.place_structures, "Beta makes none");
    on.switch_config(vanilla.clone(), None);
    assert!(on.place_structures, "back on after the swap");
    on.switch_config(beta.clone(), None);
    assert!(!on.place_structures);
    on.switch_config(vanilla.clone(), None);
    assert!(on.place_structures);
    // a level with generate-structures off stays without
    let mut off = ChunkSource::with_config(SEED, WorldGeneratorType::Default, false, beta);
    off.switch_config(vanilla, None);
    assert!(!off.place_structures);
}
