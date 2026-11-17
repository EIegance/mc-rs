//! `GenConfig` (WG-A2): the default config is the vanilla generator, a changed config changes the output.
//!
//! The frozen hashes were taken from `worldgen_bench` BEFORE the generator was parametrised (radius 3, one run): any
//! change of the vanilla draw order, casts or constants breaks them. A non-default config must change exactly what it
//! names and never crash (no ores, no decorations, no carvers, no structures, an empty biome table slot).

#[allow(dead_code)]
#[path = "../examples/worldgen_bench.rs"]
mod bench;

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::biome_source::BiomeSource;
use mc_core::gen_config::{GenConfig, OreDist, OreSpec};
use mc_core::world::{ChunkSource, World};
use std::sync::Arc;

const BASE_RADIUS3: [(i64, u64); 4] = [
    (12345, 0xf8d5c049b76003d7),
    (1, 0xfed845a326553542),
    (424242, 0xeb503c41ecccd934),
    (-8675309, 0xa662d9d640cefe83),
];

fn argv(s: &str) -> Vec<String> {
    s.split_whitespace().map(String::from).collect()
}

#[test]
fn default_config_makes_the_pre_parametrisation_chunks() {
    let r = bench::run_on_big_stack(argv("--radius 3 --seeds 12345,1,424242,-8675309 --runs 1"));
    for (res, (seed, hash)) in r.iter().zip(BASE_RADIUS3) {
        assert_eq!(
            res.hash, hash,
            "seed {seed}: default GenConfig changed the generated chunks"
        );
    }
}

#[test]
fn default_config_large_biomes_equals_the_old_type_switch() {
    let r = bench::run_on_big_stack(argv("--radius 3 --seeds 12345,7 --runs 1 --large"));
    assert_eq!(r[0].hash, 0xc08ba34fd184373f);
    assert_eq!(r[1].hash, 0x81dfce85faebfea8);
}

/// Generates the (2r+1)^2 chunks around the origin with `cfg` (call it inside [`big`]).
fn make(seed: i64, cfg: GenConfig, radius: i32, structures: bool) -> World {
    let mut w = World::new(true);
    w.source = Some(Box::new(ChunkSource::with_config(
        seed,
        WorldGeneratorType::Default,
        structures,
        Arc::new(cfg),
    )));
    w.seed_unpinned(seed);
    for cx in -radius..=radius {
        for cz in -radius..=radius {
            w.load_chunk(cx, cz);
        }
    }
    w
}

/// Runs a test body on a big stack (population recurses deeply); `World` is not `Send`, so everything stays inside.
fn big(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(f)
        .unwrap()
        .join()
        .unwrap();
}

/// How many blocks of `id` the chunks within `radius` (all populated) hold.
fn count(w: &World, radius: i32, id: i32) -> usize {
    let mut n = 0;
    for cx in -radius..=radius {
        for cz in -radius..=radius {
            let c = w.chunk(cx, cz).expect("loaded");
            for x in 0..16 {
                for z in 0..16 {
                    for y in 0..128 {
                        if c.get_block(x, y, z) == id {
                            n += 1;
                        }
                    }
                }
            }
        }
    }
    n
}

const DIAMOND_ORE: i32 = 56;
const COAL_ORE: i32 = 16;
const WATER_STILL: i32 = 9;

#[test]
fn no_diamonds_and_bigger_veins() {
    big(|| {
        // populated chunks: radius 2 inside a radius-3 load
        let base = make(12345, GenConfig::default(), 3, false);
        let mut none = GenConfig::default();
        none.ores.retain(|o| o.block != DIAMOND_ORE);
        let nod = make(12345, none, 3, false);
        let big = GenConfig {
            ores: GenConfig::default()
                .ores
                .into_iter()
                .map(|o| {
                    if o.block == COAL_ORE {
                        OreSpec { size: 48, ..o }
                    } else {
                        o
                    }
                })
                .collect(),
            ..GenConfig::default()
        };
        let big = make(12345, big, 3, false);
        assert!(
            count(&base, 2, DIAMOND_ORE) > 0,
            "the vanilla area has diamonds"
        );
        assert_eq!(count(&nod, 2, DIAMOND_ORE), 0);
        assert!(
            count(&big, 2, COAL_ORE) > count(&base, 2, COAL_ORE) * 2,
            "bigger coal veins"
        );
    });
}

#[test]
fn an_ore_can_use_the_triangular_height() {
    big(|| {
        let cfg = GenConfig {
            ores: vec![OreSpec {
                block: DIAMOND_ORE,
                size: 16,
                count: 40.0,
                min_y: 40,
                max_y: 8,
                dist: OreDist::Triangular,
                curve: None,
                exposure: None,
            }],
            ..GenConfig::default()
        };
        let w = make(5, cfg, 2, false);
        let mut ys = Vec::new();
        for cx in -1..=1 {
            for cz in -1..=1 {
                let c = w.chunk(cx, cz).unwrap();
                for x in 0..16 {
                    for z in 0..16 {
                        for y in 0..128 {
                            if c.get_block(x, y, z) == DIAMOND_ORE {
                                ys.push(y);
                            }
                        }
                    }
                }
            }
        }
        assert!(!ys.is_empty());
        // nextInt(8) + nextInt(8) + (40 - 8): 32..=46, grown by the vein's own spread of a few blocks
        assert!(
            ys.iter().all(|&y| (28..=50).contains(&y)),
            "{:?}",
            ys.iter().min().zip(ys.iter().max())
        );
    });
}

#[test]
fn everything_off_does_not_crash() {
    big(|| {
        let mut cfg = GenConfig::default();
        cfg.ores.clear();
        cfg.carvers.caves.enabled = false;
        cfg.carvers.ravines.enabled = false;
        cfg.structures.mineshaft = false;
        cfg.structures.village = false;
        cfg.structures.stronghold = false;
        cfg.structures.temple = false;
        cfg.features.dungeon_attempts = 0.0;
        cfg.features.water_spring.count = 0.0;
        cfg.features.lava_spring.count = 0.0;
        for d in &mut cfg.decorators {
            d.tree_attempts = 0.0;
            d.grass_attempts = 0.0;
            d.flower_attempts = 0.0;
            d.sand_patch_attempts = 0.0;
            d.gravel_patch_attempts = 0.0;
            d.clay_patch_attempts = 0.0;
        }
        let w = make(99, cfg, 2, true);
        assert_eq!(count(&w, 1, DIAMOND_ORE), 0);
        assert!(w.source.as_ref().unwrap().structure_data_names().len() == 4);
    });
}

#[test]
fn caves_off_change_the_terrain_and_sea_level_moves_the_water() {
    big(|| {
        let base = make(77, GenConfig::default(), 2, false);
        let mut nc = GenConfig::default();
        nc.carvers.caves.enabled = false;
        nc.carvers.ravines.enabled = false;
        let nc = make(77, nc, 2, false);
        let air = |w: &World| count(w, 1, 0);
        assert!(air(&nc) < air(&base), "carvers remove stone");
        let mut high = GenConfig::default();
        high.terrain.sea_level = 90;
        let high = make(77, high, 2, false);
        assert!(
            count(&high, 1, WATER_STILL) > count(&base, 1, WATER_STILL),
            "a higher sea level floods more"
        );
    });
}

#[test]
fn structures_can_be_switched_off() {
    big(|| {
        // (mineshafts keep away from the origin: load a few chunks 90 chunks out; each load scans 17x17 chunks)
        let starts = |cfg: GenConfig| -> usize {
            let mut w = World::new(true);
            w.source = Some(Box::new(ChunkSource::with_config(12345, WorldGeneratorType::Default, true, Arc::new(cfg))));
            w.seed_unpinned(12345);
            for cx in 90..93 {
                for cz in 90..93 {
                    w.load_chunk(cx, cz);
                }
            }
            w.source.as_ref().unwrap().structure_start_count()
        };
        let mut cfg = GenConfig::default();
        cfg.structures.mineshaft = false;
        cfg.structures.village = false;
        cfg.structures.temple = false;
        cfg.structures.stronghold = false;
        assert!(starts(GenConfig::default()) > 0, "this area starts a structure");
        assert_eq!(starts(cfg), 0);
    });
}

#[test]
fn the_biome_table_weights_pick_the_biomes() {
    let area = |cfg: &GenConfig| {
        let mut bs = BiomeSource::with_config(2024, &cfg.layers);
        bs.get_biomes(-512, -512, 128, 128)
    };
    let base = area(&GenConfig::default());
    let mut only_desert = GenConfig::default();
    only_desert.layers.biome_table = vec![(2, 1.0)];
    let d = area(&only_desert);
    let has = |v: &[i32], id| v.contains(&id);
    assert!(
        has(&base, 4) || has(&base, 1),
        "vanilla has forests or plains here"
    );
    for id in [4, 5, 6, 21, 3] {
        assert!(!has(&d, id), "biome {id} in an all-desert table");
    }
    assert!(has(&d, 2));
    // weights: a 1:3 table gives about three times as many deserts as plains cells
    let mut w = GenConfig::default();
    w.layers.biome_table = vec![(2, 3.0), (1, 1.0)];
    let v = area(&w);
    let (de, pl) = (
        v.iter().filter(|&&b| b == 2).count(),
        v.iter().filter(|&&b| b == 1).count(),
    );
    assert!(de > pl, "desert {de} plains {pl}");
    // bigger zoom = bigger regions: fewer biome changes along a row
    let changes = |v: &[i32]| v.windows(2).filter(|p| p[0] != p[1]).count();
    let mut big = GenConfig::default();
    big.layers.zoom_count = 6;
    assert!(changes(&area(&big)) < changes(&base));
}

// ---- per-biome lake chances (biome-lakes) -----------------------------------------------------------------------------------

const LAVA_STILL: i32 = 11;

/// Blocks of `id` at `y >= y0` in the populated chunks within `radius` (the carvers' lava stays below y 11).
fn count_above(w: &World, radius: i32, id: i32, y0: i32) -> usize {
    let mut n = 0;
    for cx in -radius..=radius {
        for cz in -radius..=radius {
            let c = w.chunk(cx, cz).expect("loaded");
            for x in 0..16 {
                for z in 0..16 {
                    for y in y0..128 {
                        if c.get_block(x, y, z) == id {
                            n += 1;
                        }
                    }
                }
            }
        }
    }
    n
}

/// A config where only lava lakes can put lava above the carvers' level (no lava springs).
fn lava_lake_cfg(world_wide: f64, per_biome: Option<f64>) -> GenConfig {
    let mut c = GenConfig::default();
    c.features.lava_spring.count = -1.0;
    c.features.lava_lake_chance = world_wide;
    for d in c.decorators.iter_mut() {
        d.lava_lake_chance = per_biome;
    }
    c
}

#[test]
fn lava_lakes_follow_the_biome_chance_and_zero_is_none() {
    big(|| {
        // (a biome at 1 tries a lava lake in every chunk; the lake needs room, so only "more than at 8" is asserted)
        let vanilla = make(12345, lava_lake_cfg(8.0, None), 3, false);
        let every = make(12345, lava_lake_cfg(8.0, Some(1.0)), 3, false);
        let none_biome = make(12345, lava_lake_cfg(8.0, Some(0.0)), 3, false);
        let none_world = make(12345, lava_lake_cfg(0.0, None), 3, false);
        let (v, e) = (count_above(&vanilla, 2, LAVA_STILL, 11), count_above(&every, 2, LAVA_STILL, 11));
        assert!(v > 0, "the vanilla area has lava lakes");
        assert!(e > v, "one chunk in 1 gives more lava lakes than one in 8: {e} vs {v}");
        assert_eq!(count_above(&none_biome, 2, LAVA_STILL, 11), 0, "biomes at 0 have no lava lakes");
        assert_eq!(count_above(&none_world, 2, LAVA_STILL, 11), 0, "world-wide 0 has no lava lakes");
    });
}

/// A per-biome number equal to the world-wide one (desert biomes left unset: vanilla has no water lakes there) is the same world.
#[test]
fn a_biome_chance_equal_to_the_world_one_changes_nothing() {
    big(|| {
        let mut wide = GenConfig::default();
        wide.features.water_lake_chance = 2.0;
        wide.features.lava_lake_chance = 3.0;
        let mut each = GenConfig::default();
        each.features.water_lake_chance = 4.0;
        each.features.lava_lake_chance = 8.0;
        for d in each.decorators.iter_mut() {
            if d.biome != 2 && d.biome != 17 {
                d.water_lake_chance = Some(2.0);
            }
            d.lava_lake_chance = Some(3.0);
        }
        let (a, b) = (make(7, wide, 2, false), make(7, each, 2, false));
        for cx in -2..=2 {
            for cz in -2..=2 {
                for x in 0..16 {
                    for z in 0..16 {
                        for y in 0..128 {
                            assert_eq!(a.chunk(cx, cz).unwrap().get_block(x, y, z), b.chunk(cx, cz).unwrap().get_block(x, y, z), "({cx},{cz}) {x} {y} {z}");
                        }
                    }
                }
            }
        }
    });
}

#[test]
fn world_wide_zero_water_lakes_draws_nothing_and_does_not_crash() {
    big(|| {
        let mut c = GenConfig::default();
        c.features.water_lake_chance = 0.0;
        c.features.lava_lake_chance = 0.0;
        let w = make(99, c, 2, true);
        assert!(count(&w, 1, WATER_STILL) > 0 || count(&w, 1, 1) > 0, "the world still generates");
    });
}
