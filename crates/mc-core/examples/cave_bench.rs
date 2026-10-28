//! `cave_bench` (world gen project, WG-F6): what the cave builder costs per chunk.
//!
//!   cargo run --release -p mc-core --example cave_bench -- [--radius R] [--runs N]
//!
//! The base chunks (terrain and surface, `generate_base`) of a (2R+1)^2 area are made once; each config then carves a copy of every chunk
//! (`carve_chunk`, caves + ravines + extra carvers) and the median of N runs is printed as ms per chunk, with the cost of the copy taken off.
//! The deep band is timed the same way (`DeepGenerator::column`: the whole 128-row column with its carvers, stone mix, lakes and ores).

use mc_core::deep_gen::DeepGenerator;
use mc_core::overworld::{carve_chunk, OverworldGenerator};
use mc_worldgen_config::*;
use std::sync::Arc;
use std::time::Instant;

const SEED: i64 = 12345;

fn heavy_extras(deep: bool) -> Vec<ExtraCarver> {
    let mut big = ExtraCarver::new(ExtraKind::Caverns, deep);
    big.frequency = 0.5;
    big.size = 24.0;
    let mut holes = ExtraCarver::new(ExtraKind::Caverns, deep);
    holes.frequency = 2.0;
    holes.size = 5.0;
    let mut noise = ExtraCarver::new(ExtraKind::NoiseCaves, deep);
    noise.frequency = 2.0;
    noise.size = 3.0;
    let mut shafts = ExtraCarver::new(ExtraKind::Shafts, deep);
    shafts.frequency = 0.5;
    vec![big, holes, noise, shafts]
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.total_cmp(b));
    v[v.len() / 2]
}

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    let arg = |name: &str, default: i32| argv.iter().position(|a| a == name).and_then(|i| argv.get(i + 1)).and_then(|v| v.parse().ok()).unwrap_or(default);
    let (radius, runs) = (arg("--radius", 6), arg("--runs", 5) as usize);
    let mut gen = OverworldGenerator::with_config(SEED, Arc::new(GenConfig::default()));
    let mut bases = Vec::new();
    for cx in -radius..=radius {
        for cz in -radius..=radius {
            let mut blocks = vec![0u8; 256 * 128];
            let biomes = gen.generate_base(cx, cz, &mut blocks, &mut |_, _| {});
            bases.push((cx, cz, blocks, biomes));
        }
    }
    let n = bases.len() as f64;
    let custom = mc_core::biome::CustomBiomes::default();
    let carve_all = |k: &CarverConfig| -> (f64, u64) {
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        let t = Instant::now();
        for (cx, cz, base, biomes) in &bases {
            let mut b = base.clone();
            carve_chunk(SEED, k, *cx, *cz, &mut b, biomes, &custom, &mut |_, _| {});
            h = (h ^ b[(cx.unsigned_abs() as usize * 7 + cz.unsigned_abs() as usize) % b.len()] as u64).wrapping_mul(0x100_0000_01b3);
            std::hint::black_box(&b);
        }
        (t.elapsed().as_secs_f64() * 1000.0, h)
    };
    // the cost of the copies alone
    let copy_ms = median(
        (0..runs)
            .map(|_| {
                let t = Instant::now();
                for (_, _, base, _) in &bases {
                    std::hint::black_box(base.clone());
                }
                t.elapsed().as_secs_f64() * 1000.0
            })
            .collect(),
    );
    println!("{} chunks (radius {radius}), seed {SEED}, {runs} runs, copy of a chunk {:.4} ms", bases.len(), copy_ms / n);
    println!("surface carvers: ms per chunk (carve_chunk without the copy)");
    let mut rows: Vec<(String, CarverConfig)> = CAVE_PRESETS.iter().map(|p| (p.id.to_string(), apply_cave_preset(&CarverConfig::default(), p.id, false).unwrap())).collect();
    let heavy = CarverConfig { extra: heavy_extras(false), ..CarverConfig::default() };
    let each = heavy_extras(false);
    for (name, e) in ["big caverns", "round holes", "noise caves", "shafts"].iter().zip(each.iter()) {
        let k = CarverConfig { extra: vec![e.clone()], ..CarverConfig::default() };
        rows.push((format!("only {name}"), k));
    }
    rows.push(("heavy (4 extras)".into(), heavy));
    for (name, k) in &rows {
        let ms = median((0..runs).map(|_| carve_all(k).0).collect()) - copy_ms;
        println!("  {name:<18} {:.4} ms/chunk   ({} extras)", ms / n, k.extra.len());
    }
    println!("deep band: ms per chunk (DeepGenerator::column)");
    let deep_time = |d: &DeepConfig| {
        let g = DeepGenerator::new(SEED, d, -128);
        median(
            (0..runs)
                .map(|_| {
                    let t = Instant::now();
                    for (cx, cz, _, _) in &bases {
                        std::hint::black_box(g.column(*cx, *cz));
                    }
                    t.elapsed().as_secs_f64() * 1000.0
                })
                .collect(),
        )
    };
    let mut deep_rows: Vec<(String, DeepConfig)> = vec![("default".into(), DeepConfig::default())];
    for id in ["big-caverns", "swiss-cheese", "long-tunnels"] {
        let mut d = DeepConfig::default();
        d.carvers = apply_cave_preset(&d.carvers, id, true).unwrap();
        deep_rows.push((id.to_string(), d));
    }
    let mut d = DeepConfig::default();
    d.carvers.extra = heavy_extras(true);
    d.stone_mix = vec![StoneMix::new(13, 0.25, 24.0, -120, -20), StoneMix::new(3, 0.15, 40.0, -100, -10), StoneMix::new(49, 0.05, 16.0, -128, -60)];
    deep_rows.push(("heavy (4 extras + 3 mixes)".into(), d));
    for (name, d) in &deep_rows {
        println!("  {name:<26} {:.4} ms/chunk", deep_time(d) / n);
    }
}
