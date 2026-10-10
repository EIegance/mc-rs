//! Scans seeds for spawn areas worth an oracle capture: runs the Rust server start-up (structures off) and prints
//! the biomes present, cascaded chunk loads and a few feature counts. Usage:
//! `cargo run --release -p mc-core --example worldgen_scan -- <first seed> <count> [large]`

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::server;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let first: i64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1);
    let count: i64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(10);
    let ty = if args.get(3).map(|s| s == "large").unwrap_or(false) { WorldGeneratorType::LargeBiomes } else { WorldGeneratorType::Default };
    for seed in first..first + count {
        let r = std::panic::catch_unwind(|| {
            let started = server::start(seed, ty);
            let w = &started.world;
            let src = w.source.as_ref().unwrap();
            let mut biomes = std::collections::BTreeSet::new();
            let mut be = 0;
            for &(cx, cz) in &src.load_order {
                let c = w.chunk(cx, cz).unwrap();
                biomes.extend(c.biomes.iter().copied());
                be += c.block_entities.iter().count();
            }
            (started.spawn, biomes, src.cascades.len(), src.load_order.len(), be)
        });
        match r {
            Ok((spawn, biomes, cascades, chunks, be)) => {
                println!("seed {seed}: spawn {spawn:?} chunks {chunks} cascades {cascades} block entities {be} biomes {biomes:?}")
            }
            Err(e) => println!("seed {seed}: PANIC {:?}", e.downcast_ref::<String>().cloned().or(e.downcast_ref::<&str>().map(|s| s.to_string()))),
        }
    }
}
