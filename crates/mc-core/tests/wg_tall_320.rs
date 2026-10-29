//! A custom biome reaches y 320 and beyond in a tall world (WG-TALL-320): the highest solid block of a mountain biome.

use mc_core::overworld::OverworldGenerator;
use mc_worldgen_config::{BandBiome, BiomeColors, BiomeKind, BiomePlacement, BiomeShaping, Climate, GenConfig};
use std::sync::Arc;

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

fn config(base: f32, var: f32, peak: Option<i32>, max_height: i32) -> GenConfig {
    let mut c = GenConfig::default();
    c.terrain.max_height = max_height;
    c.band_biomes.push(biome(base, var, peak));
    c.layers.placements.push(BiomePlacement { biome: MOUNT, climate: Climate::Any, weight: 2.5 });
    c
}

/// The highest solid (not air, not water) block over a square of chunks.
fn highest(cfg: GenConfig) -> i32 {
    big(move || {
        let issues = mc_worldgen_config::validate(&cfg);
        eprintln!("issues: {issues:?}");
        let mut g = OverworldGenerator::with_config(SEED, Arc::new(cfg));
        g.set_top(512);
        let mut best = 0;
        for cx in -16..16 {
            for cz in -16..16 {
                let mut blocks = vec![0u8; 256 * g.column_height()];
                g.generate_base(cx, cz, &mut blocks, &mut |_, _| {});
                let h = blocks.len() / 256;
                for col in blocks.chunks(h) {
                    if let Some(p) = col.iter().rposition(|&b| b != 0 && b != 8 && b != 9) {
                        best = best.max(p as i32);
                    }
                }
            }
        }
        best
    })
}

#[test]
fn measure() {
    let mut out = String::new();
    for (name, cfg) in [
        ("vanilla biomes, max_height 512", config(0.1, 0.3, None, 512)),
        ("base 3.0 var 4.0", config(3.0, 4.0, None, 512)),
        ("base 3.0 var 4.0 scale 4", {
            let mut c = config(3.0, 4.0, None, 512);
            c.terrain.height_scale = 4.0;
            c
        }),
        ("peak 320 (512)", config(0.6, 0.6, Some(320), 512)),
        ("peak 320 (384)", config(0.6, 0.6, Some(320), 384)),
        ("peak 480 (512)", config(0.6, 0.6, Some(480), 512)),
    ] {
        out.push_str(&format!("MEASURE {name}: highest {}
", highest(cfg)));
    }
    panic!("{out}");
}
