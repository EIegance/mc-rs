//! A custom biome reaches y 320 and beyond in a tall world (WG-TALL-320): the highest solid block of a mountain biome.

use mc_core::overworld::OverworldGenerator;
use mc_worldgen_config::{BandBiome, BiomeColors, BiomeKind, BiomeShaping, ForceBiome, GenConfig};
use std::sync::Arc;
use std::time::Instant;

const SEED: i64 = 20261028;
const MOUNT: i32 = 40;

fn big<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new().stack_size(256 << 20).spawn(f).unwrap().join().unwrap()
}

fn biome(base: f32, var: f32, peak: Option<i32>) -> BandBiome {
    let mut b = BandBiome::frozen_peaks();
    b.name = "mount".into();
    b.id = MOUNT;
    b.title = "mount".into();
    b.kind = BiomeKind::ExtremeHills;
    b.temperature = 0.4;
    b.rainfall = 0.5;
    b.snowy = false;
    b.rainy = true;
    b.top_block = 2;
    b.filler_block = 3;
    b.colors = BiomeColors::new(0x66AA66, 0x449944, 0x3F76E4, 0x78A7FF);
    b.decorator.biome = MOUNT;
    b.decorator.kind = BiomeKind::ExtremeHills;
    b.base_height = Some(base);
    b.height_variation = Some(var);
    if let Some(p) = peak {
        b.shaping = Some(BiomeShaping { peak_height: Some(p), ..Default::default() });
    }
    b
}

/// The biome forced over the whole area (the Studio's slice hook).
fn config(base: f32, var: f32, peak: Option<i32>, max_height: i32) -> GenConfig {
    let mut c = GenConfig::default();
    c.terrain.max_height = max_height;
    c.band_biomes.push(biome(base, var, peak));
    c.layers.test_bed = Some(ForceBiome { biome: MOUNT, cx: 0, cz: 0, radius: 1 << 24 });
    c
}

/// (highest solid block, share of columns at or above 320, ms per chunk) over a square of chunks.
fn measure(cfg: GenConfig, side: i32) -> (i32, f64, f64) {
    big(move || {
        let issues = mc_worldgen_config::validate(&cfg);
        assert!(issues.is_empty(), "{issues:?}");
        let mut g = OverworldGenerator::with_config(SEED, Arc::new(cfg));
        g.set_top(512);
        let (mut best, mut high, mut cols) = (0, 0u64, 0u64);
        let t = Instant::now();
        for cx in 0..side {
            for cz in 0..side {
                let mut blocks = vec![0u8; 256 * g.column_height()];
                g.generate_base(cx, cz, &mut blocks, &mut |_, _| {});
                let h = blocks.len() / 256;
                for col in blocks.chunks(h) {
                    let p = col.iter().rposition(|&b| b != 0 && b != 8 && b != 9).unwrap_or(0) as i32;
                    best = best.max(p);
                    high += (p >= 320) as u64;
                    cols += 1;
                }
            }
        }
        (best, high as f64 / cols as f64, t.elapsed().as_secs_f64() * 1000.0 / (side * side) as f64)
    })
}

#[test]
fn measure_it() {
    let mut out = String::new();
    for (name, cfg) in [
        ("plains 0.1/0.3 max 128", config(0.1, 0.3, None, 128)),
        ("plains 0.1/0.3 max 384", config(0.1, 0.3, None, 384)),
        ("base 3.0 var 4.0 max 512", config(3.0, 4.0, None, 512)),
        ("peak 320 max 384", config(0.6, 0.6, Some(320), 384)),
        ("peak 320 max 352", config(0.6, 0.6, Some(320), 352)),
        ("peak 340 max 384", config(0.6, 0.6, Some(340), 384)),
        ("peak 360 max 416", config(0.6, 0.6, Some(360), 416)),
        ("peak 400 max 512", config(0.6, 0.6, Some(400), 512)),
        ("peak 480 max 512", config(0.6, 0.6, Some(480), 512)),
    ] {
        for side in [6, 16] {
            let (best, share, ms) = measure(cfg.clone(), side);
            out.push_str(&format!("MEASURE {name} {side}x{side}: highest {best}, columns >= 320: {:.3}, {ms:.2} ms/chunk (terrain+surface)\n", share));
        }
    }
    panic!("{out}");
}
