//! The terrain noise skips the limit noise a point does not read (`limit_need_masks`): the density grids and the blocks are
//! bit-identical to the old path, which evaluated both limit noises everywhere (`FULL_LIMIT_NOISE` forces that path).

use super::*;
use crate::biome_layer::WorldGeneratorType;
use mc_worldgen_config::{biome, BaseKind};
use std::sync::Arc;

fn hills(max_height: i32, scale: f64) -> Arc<GenConfig> {
    let mut g = GenConfig::vanilla(BaseKind::VanillaDefault);
    g.layers.biome_table = vec![(biome::EXTREME_HILLS, 1.0)];
    g.terrain.max_height = max_height;
    g.terrain.height_scale = scale;
    Arc::new(g)
}

fn grids(g: &mut OverworldGenerator, rows: i32, area: std::ops::Range<i32>, early_out: bool) -> Vec<(Vec<f64>, usize)> {
    let mut v = Vec::new();
    for cx in area.clone() {
        for cz in area.clone() {
            v.push(g.density_grid_rows(cx, cz, rows, early_out));
        }
    }
    v
}

fn same(a: &[(Vec<f64>, usize)], b: &[(Vec<f64>, usize)], what: &str) {
    assert_eq!(a.len(), b.len());
    for (n, ((ga, ca), (gb, cb))) in a.iter().zip(b).enumerate() {
        assert_eq!(ca, cb, "{what} grid {n}");
        assert_eq!(ga.len(), gb.len());
        for (i, (p, q)) in ga.iter().zip(gb).enumerate() {
            assert_eq!(p.to_bits(), q.to_bits(), "{what} grid {n} sample {i}");
        }
    }
}

#[test]
fn masks_skip_the_unread_limit_noise_only() {
    let (lo, hi) = limit_need_masks(&[-100.0, 0.0, 100.0, f64::NAN, 0.001], 8.0);
    // main / 8: -12.5 (mix < 0: low only), 0 (mix 0.5: both), 12.5 (mix > 1: high only), NaN (both), tiny (both)
    assert_eq!(lo, [true, true, false, true, true]);
    assert_eq!(hi, [false, true, true, true, true]);
}

#[test]
fn lazy_limit_noise_grids_are_bit_identical() {
    let mut total = 0usize;
    let cases: Vec<(i64, Arc<GenConfig>, bool)> = vec![
        (12345, Arc::new(GenConfig::vanilla(BaseKind::VanillaDefault)), false),
        (7, Arc::new(GenConfig::vanilla(BaseKind::VanillaDefault)), false),
        (42, Arc::new(GenConfig::vanilla(BaseKind::VanillaLargeBiomes)), false),
        (11, hills(512, 4.0), true),
        (13, hills(384, 2.5), true),
    ];
    for (seed, cfg, tall) in cases {
        for early_out in [false, true] {
            let mut g = OverworldGenerator::with_config(seed, cfg.clone());
            if tall {
                g.set_top(512);
            }
            let rows = rows_for(g.column_height());
            FULL_LIMIT_NOISE.with(|f| f.set(true));
            let want = grids(&mut g, rows, -6..6, early_out);
            FULL_LIMIT_NOISE.with(|f| f.set(false));
            let got = grids(&mut g, rows, -6..6, early_out);
            same(&got, &want, &format!("seed {seed} early_out {early_out}"));
            total += got.len();
        }
    }
    assert!(total >= 700, "{total}");
}

#[test]
fn lazy_limit_noise_chunks_are_bit_identical() {
    for seed in [12345i64, 99, -4242] {
        let mut a = OverworldGenerator::new(seed, WorldGeneratorType::Default);
        let mut b = OverworldGenerator::new(seed, WorldGeneratorType::Default);
        for cx in -4..4 {
            for cz in -4..4 {
                FULL_LIMIT_NOISE.with(|f| f.set(true));
                let want = a.generate(cx, cz);
                FULL_LIMIT_NOISE.with(|f| f.set(false));
                let got = b.generate(cx, cz);
                assert!(want.blocks == got.blocks, "seed {seed} chunk {cx},{cz}");
                assert!(want.biomes == got.biomes, "seed {seed} chunk {cx},{cz} biomes");
            }
        }
    }
}
