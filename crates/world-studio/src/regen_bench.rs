//! The Studio's regeneration bench (ST-REGEN, `mc-world-studio --regen-bench <out.txt>`; driven by `tools/scripts/studio_bench.py`): headless, no window.
//!
//! For each preview size (the area's side in chunks: 12, 16, 24, 32) and for both generators, "before" (`Gen3d::set_legacy`: every terrain edit remakes the
//! whole area, one worker fewer than the cores) and "after" (dirty regions, every core):
//! * time to the first changed chunk, to the end of the terrain + caves stage and to the end of the decoration, from nothing (cold);
//! * the same after an edit of one biome's height (a small biome and a big one), of a carver number and of a decoration number;
//! * the cold time with the preview detail "terrain + caves" and "terrain only".
//!
//! And the far field: the time to fill 1, 2 and 3 clipmap levels with the old map pass (full `build_terrain` per chunk) and with the density-corner tiles.
//! The results are lines `key=value ...`, written to the file given on the command line.

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::{Duration, Instant};

use mc_worldgen_config::{BandBiome, BiomeKind, BiomeShaping, ForceBiome, GenConfig, NoiseTerm, Terraces};
use render_vk::studio::proj;

use crate::dock::Detail;
use crate::farfield::FarEngine;
use crate::gen3d::{Gen3d, Msg3, Request};
use crate::map::{ChunkRect, MapEngine};
use crate::voxel::Kind;

const SEED: i64 = 20261102;

/// A surface biome (id 40) that exists only in a forced disc of `radius` blocks at the middle of the `n`-chunk area: what an edit of one biome looks like.
pub(crate) fn disc_config(n: i32, radius: i32) -> GenConfig {
    let mut c = GenConfig::default();
    let mut b = BandBiome::frozen_peaks();
    b.name = "bench_highlands".into();
    b.title = "Bench Highlands".into();
    b.id = 40;
    b.decorator.biome = 40;
    b.kind = BiomeKind::ExtremeHills;
    b.snowy = false;
    b.temperature = 0.4;
    b.top_block = 2;
    b.filler_block = 3;
    b.base_height = Some(0.9);
    b.height_variation = Some(0.7);
    b.shaping = Some(BiomeShaping { terraces: Some(Terraces { step: 10.0, smoothness: 0.0 }), ridged: Some(NoiseTerm::new(170.0, 40.0, 3)), ..Default::default() });
    c.band_biomes = vec![b];
    let mid = n * 8;
    c.layers.test_bed = Some(ForceBiome { biome: 40, cx: mid, cz: mid, radius });
    c
}

fn request(gen: &GenConfig, n: i32, detail: Detail) -> Request {
    Request { seed: SEED, gen: Arc::new(gen.clone()), cx0: 0, cz0: 0, n, deep: false, custom: None, detail, focus: Some((n as f64 / 2.0, n as f64 / 2.0)) }
}

/// Runs one update to its end: (first chunk ms, end of the terrain + caves stage ms, end of the decoration ms, chunks sent in stage 1).
fn run(g: &mut Gen3d, r: &Request) -> (f64, f64, f64, usize) {
    let t0 = Instant::now();
    g.update(r);
    let (mut first, mut stage1) = (None, 0usize);
    while g.running {
        assert!(t0.elapsed() < Duration::from_secs(300), "the bench job did not finish");
        for m in g.poll() {
            if let Msg3::Chunk { data, .. } = m {
                if data.kind != Kind::Full {
                    stage1 += 1;
                    first.get_or_insert(t0.elapsed().as_secs_f64() * 1000.0);
                }
            }
        }
        std::thread::sleep(Duration::from_micros(500));
    }
    let ms = |v: Option<u128>| v.map_or(f64::NAN, |v| v as f64);
    (first.unwrap_or(f64::NAN), ms(g.raw_ms), ms(g.full_ms), stage1)
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.total_cmp(b));
    v[v.len() / 2]
}

/// The median of `reps` runs of `f`, each returning (first, raw, full, sent).
fn rep(reps: usize, mut f: impl FnMut() -> (f64, f64, f64, usize)) -> (f64, f64, f64, usize) {
    let all: Vec<_> = (0..reps).map(|_| f()).collect();
    (median(all.iter().map(|a| a.0).collect()), median(all.iter().map(|a| a.1).collect()), median(all.iter().map(|a| a.2).collect()), all[all.len() / 2].3)
}

fn line(out: &mut String, what: &str, mode: &str, n: i32, (first, raw, full, sent): (f64, f64, f64, usize)) {
    let _ = writeln!(out, "gen what={what} mode={mode} n={n} first_ms={first:.0} raw_ms={raw:.0} full_ms={full:.0} stage1_chunks={sent}");
}

fn bench_generator(out: &mut String, n: i32, legacy: bool, reps: usize) {
    let cores = std::thread::available_parallelism().map(|c| c.get()).unwrap_or(2);
    let threads = if legacy { cores.saturating_sub(1).clamp(1, 8) } else { cores.clamp(2, 16) };
    let mode = if legacy { "before" } else { "after" };
    let new = || {
        let mut g = Gen3d::new(threads);
        g.set_legacy(legacy);
        g
    };
    // cold, then a small biome edit, a carver edit and a decoration edit on the same generator
    let small = disc_config(n, 40);
    let mut small_edit = small.clone();
    small_edit.band_biomes[0].base_height = Some(1.4);
    let big = disc_config(n, n * 4);
    let mut big_edit = big.clone();
    big_edit.band_biomes[0].base_height = Some(1.4);
    // (a cold run uses a fresh generator each time; so does each edit: the first run is the setup, the second is timed)
    line(out, "cold", mode, n, rep(reps, || run(&mut new(), &request(&small, n, Detail::FULL))));
    line(
        out,
        "edit_biome_small",
        mode,
        n,
        rep(reps, || {
            let mut g = new();
            run(&mut g, &request(&small, n, Detail::FULL));
            run(&mut g, &request(&small_edit, n, Detail::FULL))
        }),
    );
    line(
        out,
        "edit_biome_big",
        mode,
        n,
        rep(reps, || {
            let mut g = new();
            run(&mut g, &request(&big, n, Detail::FULL));
            run(&mut g, &request(&big_edit, n, Detail::FULL))
        }),
    );
    let mut carver = small.clone();
    carver.carvers.lava_level += 1;
    line(
        out,
        "edit_carver",
        mode,
        n,
        rep(reps, || {
            let mut g = new();
            run(&mut g, &request(&small, n, Detail::FULL));
            run(&mut g, &request(&carver, n, Detail::FULL))
        }),
    );
    let mut deco = small.clone();
    deco.decorators[4].tree_attempts += 1.0;
    line(
        out,
        "edit_decoration",
        mode,
        n,
        rep(reps, || {
            let mut g = new();
            run(&mut g, &request(&small, n, Detail::FULL));
            run(&mut g, &request(&deco, n, Detail::FULL))
        }),
    );
    if !legacy {
        for (name, d) in [("detail_terrain_caves", Detail::TERRAIN_CAVES), ("detail_terrain_only", Detail::TERRAIN_ONLY)] {
            line(out, name, mode, n, rep(reps, || run(&mut new(), &request(&small, n, d))));
        }
    }
}

/// Seconds until `levels` clipmap levels around the origin are filled by the old map pass, and by the corner tiles.
fn bench_far(out: &mut String, levels: usize) {
    let gen = GenConfig::default();
    let lv = proj::clip_levels(0.0, 0.0, 8, proj::CLIP_SIZE, levels);
    let outer = lv.last().unwrap().rect();
    let rect = ChunkRect { x0: outer[0].div_euclid(16), z0: outer[1].div_euclid(16), x1: outer[2].div_euclid(16), z1: outer[3].div_euclid(16) };
    let t = Instant::now();
    let mut old = MapEngine::new(MapEngine::default_threads());
    old.set_inputs(SEED, &gen);
    old.want(rect);
    while old.pending() > 0 && t.elapsed() < Duration::from_secs(300) {
        old.poll();
        std::thread::sleep(Duration::from_micros(500));
    }
    old.poll();
    let before = t.elapsed().as_secs_f64() * 1000.0;
    drop(old);
    let t = Instant::now();
    let mut e = FarEngine::new(std::thread::available_parallelism().map(|c| c.get()).unwrap_or(2).clamp(2, 16));
    e.set_inputs(SEED, &gen);
    e.want(&lv, [0.0, 0.0]);
    while e.pending() > 0 && t.elapsed() < Duration::from_secs(300) {
        e.poll();
        std::thread::sleep(Duration::from_micros(500));
    }
    e.poll();
    let after = t.elapsed().as_secs_f64() * 1000.0;
    let _ = writeln!(out, "far levels={levels} reach_blocks={} map_pass_chunks={} map_pass_ms={before:.0} corner_tiles={} corner_tiles_ms={after:.0}", outer[2], rect.count(), e.fresh());
}

/// Single-thread cost of one far tile, both ways (ms per chunk).
fn bench_tile(out: &mut String) {
    let spec = crate::map::Spec { id: 1, seed: SEED, gen: Arc::new(GenConfig::default()) };
    let chunks: Vec<(i32, i32)> = (0..20).flat_map(|z| (0..20).map(move |x| (x * 3 - 30, z * 3 - 30))).collect();
    let mut g = crate::map::new_generator(&spec);
    let mut scratch = Vec::new();
    let t = Instant::now();
    for &(cx, cz) in &chunks {
        let _ = crate::map::sample_heights(&mut g, cx, cz, &mut scratch);
        let _ = crate::map::sample_biomes(&mut g, cx, cz);
    }
    let old = t.elapsed().as_secs_f64() * 1000.0 / chunks.len() as f64;
    let mut g = crate::map::new_generator(&spec);
    let t = Instant::now();
    for &(cx, cz) in &chunks {
        let _ = crate::farfield::tile_of(&mut g, cx, cz, true);
    }
    let new = t.elapsed().as_secs_f64() * 1000.0 / chunks.len() as f64;
    let mut g = crate::map::new_generator(&spec);
    let t = Instant::now();
    for &(cx, cz) in &chunks {
        let _ = crate::farfield::tile_of(&mut g, cx, cz, false);
    }
    let coarse = t.elapsed().as_secs_f64() * 1000.0 / chunks.len() as f64;
    let _ = writeln!(out, "tile map_pass_ms_per_chunk={old:.3} corner_tile_ms_per_chunk={new:.3} coarse_tile_ms_per_chunk={coarse:.3}");
}

/// `--regen-bench <out.txt> [--quick]`: runs everything and writes the lines.
pub fn run_cli(args: &[String]) {
    let path = args.iter().position(|a| a == "--regen-bench").and_then(|i| args.get(i + 1)).cloned().unwrap_or_else(|| "regen-bench.txt".into());
    let quick = args.iter().any(|a| a == "--quick");
    // `--sizes 32,48`: only these area sides (the builder's limit check)
    let sizes: Vec<i32> = args.iter().position(|a| a == "--sizes").and_then(|i| args.get(i + 1)).map(|v| v.split(',').filter_map(|n| n.trim().parse().ok()).collect()).unwrap_or_default();
    if !sizes.is_empty() {
        return run_with(&path, &sizes, if quick { 1 } else { 3 });
    }
    run_with(&path, if quick { &[12, 16] } else { &[12, 16, 24, 32] }, if quick { 1 } else { 3 });
}

/// The bench for `sizes` (area sides in chunks), the median of `reps` runs per number; the lines go to `path` as they are made.
pub fn run_with(path: &str, sizes: &[i32], reps: usize) {
    let cores = std::thread::available_parallelism().map(|c| c.get()).unwrap_or(0);
    let mut out = format!("host cores={cores} reps={reps}
");
    let write = |out: &str| {
        let _ = std::fs::write(path, out);
    };
    bench_tile(&mut out);
    write(&out);
    for &n in sizes {
        for legacy in [true, false] {
            bench_generator(&mut out, n, legacy, reps);
            write(&out);
        }
    }
    for levels in 1..=3 {
        bench_far(&mut out, levels);
        write(&out);
    }
    out.push_str("done
");
    write(&out);
}

#[cfg(test)]
mod tests {
    /// The bench as a test for the VM (`MC_REGEN_BENCH=quick|full`; without it the test does nothing). It fails on purpose with the result text, which is
    /// how the test runner shows it.
    #[test]
    fn regen_bench_on_this_machine() {
        let Ok(mode) = std::env::var("MC_REGEN_BENCH") else { return };
        let dir = std::env::temp_dir().join(format!("regen-bench-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("out.txt");
        let sizes: Vec<i32> = mode.split(',').filter_map(|n| n.trim().parse().ok()).collect();
        if !sizes.is_empty() {
            // MC_REGEN_BENCH=32,48: just these area sides, one run each (the builder's limit)
            super::run_with(path.to_str().unwrap(), &sizes, 1);
        } else if mode == "quick" {
            super::run_with(path.to_str().unwrap(), &[12, 16], 1);
        } else {
            super::run_with(path.to_str().unwrap(), &[12, 16, 24, 32], 2);
        }
        let text = std::fs::read_to_string(&path).unwrap();
        panic!("REGEN-BENCH-RESULT
{text}REGEN-BENCH-END");
    }
}
