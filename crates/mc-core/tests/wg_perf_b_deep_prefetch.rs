//! WG-PERF-B #6: the Deep's pristine sections made by the worker pool (sweep prefetch, `perf-layer`) are the sections the tick thread makes
//! inline: a world whose player wakes the Deep through sweeps has the same blocks as one that reads them cold. Without the feature both
//! worlds make them inline and the test is the sanity check of the sweep path.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::chunk::Chunk;
use mc_core::world::{ChunkSource, World};
use mc_worldgen_config::{DeepConfig, GenConfig, WorldBounds};
use std::sync::Arc;

const SEED: i64 = 4711;

fn flat_chunk(cx: i32, cz: i32) -> Chunk {
    let mut blocks = [0u8; 256];
    for (y, b) in blocks.iter_mut().enumerate().take(64) {
        *b = if y == 0 || (y < 3 && (cx + cz + y as i32) % 2 == 0) { 7 } else { 1 };
    }
    let mut c = Chunk::from_flat_layers(&blocks, &[0u8; 256], cx, cz, true);
    c.populate_height_map(true);
    c
}

fn world(deep: DeepConfig) -> World {
    let cfg = GenConfig { deep, ..GenConfig::default() };
    let mut w = World::new(true);
    w.source = Some(Box::new(ChunkSource::with_config(SEED, WorldGeneratorType::Default, false, Arc::new(cfg))));
    w.set_bounds(WorldBounds::TALL);
    w.enable_deep_generation();
    for cx in -3..=3 {
        for cz in -3..=3 {
            w.insert_chunk(flat_chunk(cx, cz));
        }
    }
    w
}

fn deep_blocks(w: &mut World, cx: i32, cz: i32) -> Vec<i32> {
    let mut v = Vec::with_capacity(16 * 16 * 128);
    for x in 0..16 {
        for z in 0..16 {
            for y in -128..0 {
                v.push(w.get_block(cx * 16 + x, y, cz * 16 + z));
            }
        }
    }
    v
}

fn same_deep_after_sweeps(deep: DeepConfig) {
    // the cold world: nobody sweeps, the first read of each column makes its sections inline
    let mut cold = world(deep.clone());
    // the swept world: a player below y 64 (prefetch) and then below y 32 (wake), a few sweeps apart
    let mut swept = world(deep);
    swept.players = vec![(8.0, 50.0, 8.0)];
    swept.band_sweep();
    std::thread::sleep(std::time::Duration::from_millis(400));
    swept.players = vec![(8.0, 20.0, 8.0)];
    swept.band_sweep();
    swept.band_sweep();
    for (cx, cz) in [(0, 0), (-1, 1), (2, -2), (3, 3), (-3, -3)] {
        assert!(deep_blocks(&mut cold, cx, cz) == deep_blocks(&mut swept, cx, cz), "deep column {cx},{cz}");
    }
}

#[test]
fn prefetched_deep_equals_inline_default_deep() {
    same_deep_after_sweeps(DeepConfig::default());
}

#[test]
fn prefetched_deep_equals_inline_with_ruins() {
    let deep = DeepConfig { ruins: true, ..DeepConfig::default() };
    same_deep_after_sweeps(deep);
}

/// A column that is not loaded, a world without a player and a player far above the Deep: the sweep neither crashes nor queues anything that
/// changes a block.
#[test]
fn sweeps_without_a_reason_to_prefetch_change_nothing() {
    let mut cold = world(DeepConfig::default());
    let mut w = world(DeepConfig::default());
    w.band_sweep();
    w.players = vec![(8.0, 200.0, 8.0), (4000.0, 20.0, 4000.0)];
    w.band_sweep();
    assert!(deep_blocks(&mut cold, 1, 1) == deep_blocks(&mut w, 1, 1));
}

/// The tick span of a descent into the Deep, printed (`--nocapture`; needs `--features mc-core/perf-layer` for the worker pool, else both rows are the inline
/// path): the longest `band_sweep` call while a player goes below y 32 over a 7 x 7 column area, with the Deep made inline by the sweep (no earlier player
/// below y 64: the old behaviour) against made by the pool (a player at y 50 first, a pause, then the descent).
#[test]
fn descent_tick_span_report() {
    fn descent(prefetch: bool) -> (f64, f64) {
        let mut w = world(DeepConfig::default());
        if prefetch {
            w.players = vec![(8.0, 50.0, 8.0)];
            w.band_sweep();
            std::thread::sleep(std::time::Duration::from_millis(1500));
        }
        w.players = vec![(8.0, 20.0, 8.0)];
        let (mut max, mut sum) = (0.0f64, 0.0f64);
        for _ in 0..6 {
            let t = std::time::Instant::now();
            w.band_sweep();
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            max = max.max(ms);
            sum += ms;
        }
        (max, sum)
    }
    for round in 0..3 {
        let (im, is) = descent(false);
        let (pm, ps) = descent(true);
        println!("TICKSPAN round {round}: inline max sweep {im:.2} ms (6 sweeps {is:.2} ms); with the pool max sweep {pm:.2} ms (6 sweeps {ps:.2} ms)");
    }
}
