//! WG-DEC: decimal values of the world generation config. Whole numbers draw exactly as before; fractions are an extra roll
//! (counts), a fixed-point chance (1 in N) or a cumulative-weight pick (biome weights).

use mc_core::biome_layer::{Layer, WorldGeneratorType};
use mc_core::gen_config::{biome, GenConfig, LayerConfig};
use mc_core::gen_draw;
use mc_core::world::{ChunkSource, World};
use mc_jvm::JavaRandom;
use mc_worldgen_config::{validate, WorldgenConfig};
use std::sync::Arc;

fn big(f: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap();
}

fn make(seed: i64, cfg: GenConfig, radius: i32) -> World {
    let mut w = World::new(true);
    w.source = Some(Box::new(ChunkSource::with_config(seed, WorldGeneratorType::Default, false, Arc::new(cfg))));
    w.seed_unpinned(seed);
    for cx in -radius..=radius {
        for cz in -radius..=radius {
            w.load_chunk(cx, cz);
        }
    }
    w
}

/// FNV-1a over the block ids of the chunks within `radius`.
fn signature(w: &World, radius: i32) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for cx in -radius..=radius {
        for cz in -radius..=radius {
            let c = w.chunk(cx, cz).expect("loaded");
            for x in 0..16 {
                for z in 0..16 {
                    for y in 0..128 {
                        h = (h ^ c.get_block(x, y, z) as u64).wrapping_mul(0x100000001b3);
                    }
                }
            }
        }
    }
    h
}

fn count_blocks(w: &World, radius: i32, id: i32) -> usize {
    let mut n = 0;
    for cx in -radius..=radius {
        for cz in -radius..=radius {
            let c = w.chunk(cx, cz).expect("loaded");
            for x in 0..16 {
                for z in 0..16 {
                    for y in 0..128 {
                        n += (c.get_block(x, y, z) == id) as usize;
                    }
                }
            }
        }
    }
    n
}

fn biome_map(cfg: &LayerConfig, seed: i64) -> Vec<i32> {
    let (mut l, _) = Layer::init_config(seed, cfg);
    l.get_area(-256, -256, 512, 512)
}

fn desert_share(map: &[i32]) -> f64 {
    let land = map.iter().filter(|&&b| b != 0 && b != 7 && b != 24).count() as f64;
    map.iter().filter(|&&b| b == biome::DESERT || b == 17).count() as f64 / land
}

#[test]
fn whole_numbers_draw_nothing_extra() {
    // a whole count leaves the Random where it was; a whole "1 in N" is nextInt(N) == 0
    let a = JavaRandom::new(77);
    let b = JavaRandom::new(77);
    assert_eq!(gen_draw::count(&a, 5.0), 5);
    assert_eq!(gen_draw::count(&a, -999.0), -999);
    assert_eq!(a.next_int_bounded(1000), b.next_int_bounded(1000));
    for _ in 0..200 {
        assert_eq!(gen_draw::one_in(&a, 7.0), b.next_int_bounded(7) == 0);
    }
}

#[test]
fn fractional_count_has_the_expected_average() {
    let r = JavaRandom::new(1234);
    let n = 200_000;
    let sum: i64 = (0..n).map(|_| gen_draw::count(&r, 2.5) as i64).sum();
    let mean = sum as f64 / n as f64;
    assert!((mean - 2.5).abs() < 0.01, "mean {mean}");
    let r = JavaRandom::new(99);
    let hits = (0..n).filter(|_| gen_draw::one_in(&r, 2.5)).count() as f64 / n as f64;
    assert!((hits - 0.4).abs() < 0.01, "1 in 2.5 hit {hits}");
}

#[test]
fn a_desert_weight_of_half_halves_the_desert() {
    let vanilla = LayerConfig::vanilla(WorldGeneratorType::Default);
    let mut half = vanilla.clone();
    for e in half.biome_table.iter_mut() {
        if e.0 == biome::DESERT {
            e.1 = 0.5;
        }
    }
    let (mut v, mut h) = (0.0, 0.0);
    for seed in 1i64..=16 {
        v += desert_share(&biome_map(&vanilla, seed));
        h += desert_share(&biome_map(&half, seed));
    }
    let ratio = h / v;
    eprintln!("desert share ratio {ratio}");
    // vanilla 1/7 of the warm picks, now 0.5/6.5: a ratio of 0.54
    assert!((0.35..0.72).contains(&ratio), "desert share ratio {ratio}");
}

#[test]
fn equal_fractional_weights_and_whole_weights_pick_alike() {
    let vanilla = LayerConfig::vanilla(WorldGeneratorType::Default);
    let mut halves = vanilla.clone();
    halves.biome_table.iter_mut().for_each(|e| e.1 = 0.5);
    assert_eq!(biome_map(&vanilla, 5), biome_map(&halves, 5), "equal weights keep the original nextInt(n) pick");
    // whole weights keep the expanded-table pick of before decimals
    let mut twos = vanilla.clone();
    twos.biome_table.iter_mut().for_each(|e| e.1 = 2.0);
    assert_eq!(twos.pick_table().bound(), 14);
}

#[test]
fn whole_valued_decimals_keep_the_chunks_and_a_fraction_changes_them() {
    big(|| {
        let base = make(12345, GenConfig::default(), 3);
        // 3 attempts written as 3.0 is the same number
        let mut same = GenConfig::default();
        same.decorators[4].tree_attempts += 0.0;
        assert_eq!(signature(&base, 2), signature(&make(12345, same, 3), 2));
        // forests with 10.5 trees: more logs than with 10, fewer than with 11 (same world)
        let logs = |trees: f64| {
            let mut n = 0;
            for seed in [12345, 7, 99] {
                let mut c = GenConfig::default();
                for d in c.decorators.iter_mut().filter(|d| d.tree_attempts >= 0.0) {
                    d.tree_attempts = trees;
                }
                n += count_blocks(&make(seed, c, 4), 3, 17);
            }
            n
        };
        let (a, b, c) = (logs(2.0), logs(2.5), logs(3.0));
        assert!(a < c, "{a} {c}");
        assert!(b > a && b < c, "2.5 trees between 2 and 3: {a} {b} {c}");
    });
}

#[test]
fn decimal_configs_validate_and_round_trip() {
    let mut cfg = WorldgenConfig::vanilla();
    cfg.gen.layers.biome_table[0].1 = 0.25;
    cfg.gen.carvers.caves.rarity = 7.5;
    cfg.gen.ores[0].count = 2.5;
    cfg.gen.decorators[4].tree_attempts = 3.75;
    assert!(validate(&cfg.gen).is_empty(), "{:?}", validate(&cfg.gen));
    let text = cfg.pretty_json();
    let back = WorldgenConfig::load(&text).unwrap();
    assert_eq!(back.gen, cfg.gen);
    assert_eq!(back.content_hash(), cfg.content_hash());
    assert_ne!(cfg.content_hash(), WorldgenConfig::vanilla().content_hash());
}
