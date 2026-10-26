//! The tick thread's cost of the 900-tick autosave on an explored world (docs/PERF.md item 8):
//!   cargo run --release -p mc-server --example autosave_bench -- DIR RADIUS inline|queued [ROUNDS]
//! Generates (or loads from DIR) a (2 RADIUS + 1)^2 chunk area of the overworld, then saves it ROUNDS times, printing the
//! milliseconds the calling (tick) thread was held, and for the queued storage the time the IO thread needed after that.
//! `inline` is the storage as it was before the File IO Thread (everything on the caller); `queued` is the server's.

use mc_core::biome_layer::WorldGeneratorType;
use mc_core::world::storage::RegionStorage;
use std::time::Instant;

fn main() {
    // (the world generation recurses deeper than the 1 MB main thread stack of Windows)
    std::thread::Builder::new().stack_size(512 << 20).spawn(real_main).unwrap().join().unwrap();
}

fn real_main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = std::path::PathBuf::from(args.first().expect("DIR"));
    let radius: i32 = args.get(1).expect("RADIUS").parse().expect("RADIUS");
    let profile = args.get(2).map(String::as_str) == Some("profile");
    let queued = match args.get(2).map(String::as_str) {
        Some("queued") => true,
        Some("inline") | Some("profile") => false,
        _ => panic!("inline | queued | profile"),
    };
    let rounds: usize = args.get(3).map_or(3, |r| r.parse().expect("ROUNDS"));
    let started = mc_core::server::start_with(4242, WorldGeneratorType::Default, true);
    let mut world = started.world;
    world.seed_unpinned(12345);
    let mut storage = RegionStorage::new(&dir);
    storage.set_async_io(queued);
    world.storage = Some(storage);
    world.init_weather_and_darkness();
    let t = Instant::now();
    for cx in -radius..=radius {
        for cz in -radius..=radius {
            world.load_chunk(cx, cz);
        }
    }
    eprintln!("{} chunks requested in {:.1} s", (radius * 2 + 1) * (radius * 2 + 1), t.elapsed().as_secs_f64());
    // (a first save: the world on disk, the way a long-running server has it)
    world.save_all_chunks().expect("saves");
    if profile {
        // where the tick thread's time goes: the NBT trees, their encoding, zlib
        let keys: Vec<(i32, i32)> = (-radius..=radius).flat_map(|x| (-radius..=radius).map(move |z| (x, z))).collect();
        let t = Instant::now();
        let roots: Vec<_> = keys.iter().map(|&(x, z)| world.saved_chunk_root(x, z)).collect();
        let build = t.elapsed();
        let t = Instant::now();
        let encoded: Vec<Vec<u8>> = roots.iter().map(|r| mc_core::nbt::write_ref(&mc_jvm::JString::new(), r).unwrap()).collect();
        let encode = t.elapsed();
        let t = Instant::now();
        let packed: usize = encoded.iter().map(|b| mc_core::compression::zlib_compress(b).len()).sum();
        let zlib = t.elapsed();
        let t = Instant::now();
        drop(roots);
        let drop_trees = t.elapsed();
        println!(
            "{} chunks: build trees {:.0} ms, encode {:.0} ms ({} MB), zlib {:.0} ms ({} MB), drop trees {:.0} ms",
            keys.len(),
            build.as_secs_f64() * 1e3,
            encode.as_secs_f64() * 1e3,
            encoded.iter().map(Vec::len).sum::<usize>() >> 20,
            zlib.as_secs_f64() * 1e3,
            packed >> 20,
            drop_trees.as_secs_f64() * 1e3
        );
        return;
    }
    for round in 0..rounds {
        // a few ticks of game time between saves, as the server has
        for _ in 0..20 {
            world.tick_server();
        }
        let t = Instant::now();
        if queued {
            world.autosave_chunks();
            let held = t.elapsed();
            let t2 = Instant::now();
            world.wait_chunk_io();
            println!("round {round}: autosave held the tick thread {:.1} ms; the IO thread needed {:.1} ms more", held.as_secs_f64() * 1e3, t2.elapsed().as_secs_f64() * 1e3);
        } else {
            world.save_all_chunks().expect("saves");
            println!("round {round}: autosave held the tick thread {:.1} ms", t.elapsed().as_secs_f64() * 1e3);
        }
    }
}
