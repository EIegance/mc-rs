//! The Studio's test bed (world gen project, WG-F3): `LayerConfig::test_bed` forces one biome into a disc of the layer stack's output, through the real
//! generator. Without it (and with a radius of 0) the stack is the config's own; the forced field never reaches the document or its hash.

use mc_core::biome_source::BiomeSource;
use mc_core::overworld::OverworldGenerator;
use mc_worldgen_config::{BandBiome, BiomeColors, BiomeKind, BiomePlacement, Climate, ForceBiome, GenConfig};
use std::sync::Arc;

const SEED: i64 = 777_003;
const CUSTOM: i32 = 40;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

fn config() -> GenConfig {
    let mut c = GenConfig::default();
    let mut b = BandBiome::frozen_peaks();
    b.name = "peaks".into();
    b.id = CUSTOM;
    b.title = "peaks".into();
    b.kind = BiomeKind::ExtremeHills;
    b.temperature = 0.4;
    b.snowy = false;
    b.top_block = 2;
    b.filler_block = 3;
    b.colors = BiomeColors { grass: 0x66AA66, foliage: 0x449944, water: 0x3F76E4, sky: 0x78A7FF };
    b.decorator.biome = CUSTOM;
    b.decorator.kind = BiomeKind::ExtremeHills;
    b.base_height = Some(1.0);
    b.height_variation = Some(0.8);
    c.band_biomes.push(b);
    c.layers.placements.push(BiomePlacement { biome: CUSTOM, climate: Climate::Any, weight: 2.0 });
    c
}

fn forced(cfg: &GenConfig, f: ForceBiome) -> GenConfig {
    let mut c = cfg.clone();
    c.layers.test_bed = Some(f);
    c
}

const CENTRE: ForceBiome = ForceBiome { biome: CUSTOM, cx: 40, cz: -24, radius: 96 };

#[test]
fn the_disc_is_the_forced_biome_and_the_rest_is_the_stack_unchanged() {
    let cfg = config();
    let mut plain = BiomeSource::with_gen_config(SEED, &cfg);
    let mut bed = BiomeSource::with_gen_config(SEED, &forced(&cfg, CENTRE));
    // block resolution: 256 x 256 around the centre
    let (x0, z0, n) = (CENTRE.cx - 128, CENTRE.cz - 128, 256);
    let a = plain.get_biomes(x0, z0, n, n);
    let b = bed.get_biomes(x0, z0, n, n);
    let (mut inside, mut outside) = (0, 0);
    for j in 0..n {
        for i in 0..n {
            let (bx, bz) = ((x0 + i) as i64 - CENTRE.cx as i64, (z0 + j) as i64 - CENTRE.cz as i64);
            let d2 = bx * bx + bz * bz;
            let k = (i + j * n) as usize;
            if d2 <= 90 * 90 {
                // (well inside: the cells are 4 blocks wide and the Voronoi zoom jitters their edges)
                assert_eq!(b[k], CUSTOM, "({bx}, {bz}) is inside the disc");
                inside += 1;
            } else if d2 >= 104 * 104 {
                assert_eq!(b[k], a[k], "({bx}, {bz}) is outside the disc");
                outside += 1;
            }
        }
    }
    assert!(inside > 20_000 && outside > 10_000, "{inside} / {outside}");
    assert!((0..a.len()).any(|k| a[k] != b[k]), "the seed has other biomes there, so the disc changed something");
    // the noise grid (1/4 resolution, what the terrain blend reads) is forced the same way
    let na = plain.get_noise_biomes(CENTRE.cx / 4 - 40, CENTRE.cz / 4 - 40, 80, 80);
    let nb = bed.get_noise_biomes(CENTRE.cx / 4 - 40, CENTRE.cz / 4 - 40, 80, 80);
    for j in 0..80 {
        for i in 0..80 {
            let (cx, cz) = (CENTRE.cx / 4 - 40 + i, CENTRE.cz / 4 - 40 + j);
            let k = (i + j * 80) as usize;
            assert_eq!(nb[k], if CENTRE.forces_cell(cx, cz) { CUSTOM } else { na[k] }, "cell {cx},{cz}");
        }
    }
    // and the climate readers see the forced biome (they read the block-resolution layer)
    let t = bed.get_temperatures(CENTRE.cx, CENTRE.cz, 1, 1)[0];
    assert!((t - 0.4).abs() < 1e-3, "{t}");
}

#[test]
fn no_forced_biome_is_the_stack_of_the_config() {
    let cfg = config();
    let mut plain = BiomeSource::with_gen_config(SEED, &cfg);
    // a radius of 0 forces nothing; neither does leaving the field out
    let mut zero = BiomeSource::with_gen_config(SEED, &forced(&cfg, ForceBiome { radius: 0, ..CENTRE }));
    let mut none = BiomeSource::with_gen_config(SEED, &cfg.clone());
    let (a, b, c) = (plain.get_biomes(-300, -300, 600, 600), zero.get_biomes(-300, -300, 600, 600), none.get_biomes(-300, -300, 600, 600));
    assert!(a == b && a == c);
}

#[test]
fn chunks_away_from_the_disc_are_the_generators_own_and_the_disc_is_shaped_by_the_biome() {
    big(|| {
        let cfg = config();
        let mut plain = OverworldGenerator::with_config(SEED, Arc::new(cfg.clone()));
        let mut bed = OverworldGenerator::with_config(SEED, Arc::new(forced(&cfg, CENTRE)));
        // chunks wholly outside the disc and its blend margin: byte for byte the server's
        let mut checked = 0;
        for cz in -14..=14 {
            for cx in -12..=14 {
                let (mx, mz) = ((cx * 16 + 8 - CENTRE.cx) as f64, (cz * 16 + 8 - CENTRE.cz) as f64);
                if (mx * mx + mz * mz).sqrt() < CENTRE.radius as f64 + 56.0 {
                    continue;
                }
                let (a, b) = (plain.generate(cx, cz), bed.generate(cx, cz));
                assert!(a.blocks == b.blocks && a.biomes == b.biomes, "chunk {cx},{cz} differs outside the test bed");
                checked += 1;
            }
        }
        assert!(checked > 300, "{checked}");
        // the centre chunk is the custom biome and higher than the plain stack's ground
        let (a, b) = (plain.generate(2, -2), bed.generate(2, -2));
        assert!(b.biomes.iter().all(|&x| x == CUSTOM as u8));
        let h = |c: &mc_core::overworld::RawChunk| (0..256usize).map(|i| (0..plain.column_height()).rev().find(|&y| c.blocks[i * plain.column_height() + y] != 0).unwrap_or(0)).sum::<usize>();
        assert_ne!(h(&a), h(&b));
    });
}
