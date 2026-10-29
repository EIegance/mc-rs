//! A custom biome reaches y 320 and beyond in a tall world (WG-TALL-320): the highest solid block of a mountain biome, what cuts it off
//! (the config's height limit, the world's top) and what a tall biome costs.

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

/// The biome forced over the whole area (the Studio's slice hook, which the server's generator honours too).
fn config(base: f32, var: f32, peak: Option<i32>, max_height: i32) -> GenConfig {
    let mut c = GenConfig::default();
    c.terrain.max_height = max_height;
    c.band_biomes.push(biome(base, var, peak));
    c.layers.test_bed = Some(ForceBiome { biome: MOUNT, cx: 0, cz: 0, radius: 1 << 24 });
    c
}

/// (highest solid block, share of columns at or above 320, ms per chunk of terrain + surface) over a square of chunks of a world `top` high.
fn measure(cfg: GenConfig, side: i32, top: i32) -> (i32, f64, f64) {
    big(move || {
        let issues = mc_worldgen_config::validate(&cfg);
        assert!(issues.is_empty(), "{issues:?}");
        let mut g = OverworldGenerator::with_config(SEED, Arc::new(cfg));
        g.set_top(top);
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

/// The Studio's field `Peak y` 320: the crests of a big area stand at 320 and above (374 measured over 16 x 16 chunks), under the limit.
#[test]
fn a_peak_320_biome_reaches_320_in_a_tall_world() {
    let (best, share, _) = measure(config(0.6, 0.6, Some(320), 384), 16, 512);
    assert!(best >= 320 && best < 384, "highest block y {best}");
    assert!(share > 0.02, "{share} of the columns reach 320");
}

/// A peak near the top of the tallest world: even a small area holds ground above 320, and the density fade keeps it under the top.
#[test]
fn a_peak_480_biome_fills_a_small_area_above_320() {
    let (best, share, _) = measure(config(0.6, 0.6, Some(480), 512), 6, 512);
    assert!(best >= 320 && best < 512, "highest block y {best}");
    assert!(share > 0.3, "{share} of the columns reach 320");
}

/// Base height 3.0 and variation 4.0 (the Studio fields' maxima), no shaping: about 360 over 16 x 16 chunks.
#[test]
fn the_biome_fields_alone_reach_320() {
    let (best, _, _) = measure(config(3.0, 4.0, None, 512), 16, 512);
    assert!(best >= 320, "highest block y {best}");
}

/// What stops a biome: the config's height limit (the default 128 is the vanilla column) and the world's top (256 unless it is a tall world).
#[test]
fn the_height_limit_and_the_world_top_cut_the_terrain() {
    let (low, _, _) = measure(config(3.0, 4.0, None, 128), 16, 512);
    assert!(low < 128, "a vanilla column holds y {low}");
    let (short, _, _) = measure(config(3.0, 4.0, None, 512), 16, 256);
    assert!(short < 256, "a vanilla-bounds world holds y {short}");
    let (cut, _, _) = measure(config(0.6, 0.6, Some(320), 512), 16, 320);
    assert!(cut < 320, "a world 320 high holds y {cut}");
    // the world's top does not change what is below it: the same chunks made for a 384 and for a 512 high world
    let (a, _, _) = measure(config(0.6, 0.6, Some(320), 384), 8, 384);
    let (b, _, _) = measure(config(0.6, 0.6, Some(320), 384), 8, 512);
    assert_eq!(a, b);
}

/// The cost of the height: plains of the same config (the early-out skips the grid rows above the ground) against a 320 mountain.
/// Run with `--nocapture` to read the numbers.
#[test]
fn cost_of_a_tall_biome() {
    let (_, _, plains) = measure(config(0.1, 0.3, None, 384), 12, 512);
    let (_, _, mountain) = measure(config(0.6, 0.6, Some(320), 384), 12, 512);
    eprintln!("ms per chunk (terrain + surface): plains {plains:.2}, mountain with peak 320 / limit 384 {mountain:.2}");
    let (_, _, tallest) = measure(config(0.6, 0.6, Some(480), 512), 12, 512);
    let (_, _, vanilla) = measure(config(0.1, 0.3, None, 128), 12, 512);
    assert!(mountain < plains * 8.0 + 2.0, "{mountain} vs {plains}");
    panic!("TIMING plains/128 {vanilla:.2} plains/384 {plains:.2} mountain 320/384 {mountain:.2} mountain 480/512 {tallest:.2}");
}
