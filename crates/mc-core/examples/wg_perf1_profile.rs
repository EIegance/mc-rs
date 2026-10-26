//! WG-PERF-1: a sampling profile (Windows, in-process; the sampler of the perf probe) of world generation, to see
//! where the ores and springs stages spend their time.
//!
//!   cargo run --release -p mc-core --example wg_perf1_profile [-- RADIUS [SEEDS]]
//!
//! Prints the top self and inclusive functions as a share of the thread's cycles, and the hottest leaf lines.

#[cfg(windows)]
#[path = "../../mc-server/examples/perf_probe/sampler.rs"]
mod sampler;

#[cfg(windows)]
fn real_main() {
    use mc_core::biome_layer::WorldGeneratorType;
    use mc_core::world::{ChunkSource, World};
    use std::collections::BTreeMap;
    let radius: i32 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(8);
    let seeds: Vec<i64> = std::env::args().nth(2).map(|s| s.split(',').filter_map(|x| x.parse().ok()).collect()).unwrap_or(vec![12345, 1, 424242]);
    let veins_mode = std::env::args().nth(2).as_deref() == Some("veins");
    if veins_mode {
        use mc_core::feature::VeinFeature;
        use mc_jvm::JavaRandom;
        const VEINS: [(i32, i32, i32, i32, i32); 7] =
            [(20, 3, 32, 0, 128), (10, 13, 32, 0, 128), (20, 16, 16, 0, 128), (20, 15, 8, 0, 64), (2, 14, 8, 0, 32), (8, 73, 7, 0, 16), (1, 56, 7, 0, 16)];
        let mk = || {
            let mut world = World::new(true);
            world.source = Some(Box::new(ChunkSource::new(12345, WorldGeneratorType::Default, false)));
            world.seed_unpinned(12345);
            for cx in -3..=3 {
                for cz in -3..=3 {
                    world.load_chunk(cx, cz);
                }
            }
            world
        };
        let mut worlds: Vec<World> = (0..radius).map(|_| mk()).collect();
        let s = sampler::Sampler::start(200);
        for (rep, world) in worlds.iter_mut().enumerate() {
            let rnd = JavaRandom::new(1000 + rep as i64);
            for (ox, oz) in (0..12).flat_map(|_| [(0, 0), (16, 0), (0, 16), (-16, 0)]) {
                for &(count, block, size, min, max) in &VEINS {
                    for _ in 0..count {
                        let vx = ox + rnd.next_int_bounded(16);
                        let vy = rnd.next_int_bounded(max - min) + min;
                        let vz = oz + rnd.next_int_bounded(16);
                        VeinFeature::new(block, size).place(world, &rnd, vx, vy, vz);
                    }
                }
            }
        }
        report(s.finish());
        return;
    }
    let s = sampler::Sampler::start(500);
    for &seed in &seeds {
        let mut world = World::new(true);
        world.source = Some(Box::new(ChunkSource::new(seed, WorldGeneratorType::Default, false)));
        world.seed_unpinned(seed);
        for cx in -radius..=radius {
            for cz in -radius..=radius {
                world.load_chunk(cx, cz);
            }
        }
    }
    report(s.finish());
}

#[cfg(windows)]
fn report(samples: sampler::Samples) {
    use std::collections::BTreeMap;
    let mut syms = sampler::Symbols::new();
    let mut offset = 0usize;
    let mut selfw: BTreeMap<String, u64> = BTreeMap::new();
    let mut total: BTreeMap<String, u64> = BTreeMap::new();
    let mut lines: BTreeMap<String, u64> = BTreeMap::new();
    let mut all = 0u64;
    for &(_, w, n) in &samples.head {
        let frames = &samples.frames[offset..offset + n as usize];
        offset += n as usize;
        let mut stack: Vec<String> = Vec::new();
        for (i, &a) in frames.iter().enumerate() {
            for f in syms.resolve(a, i > 0) {
                stack.push(f.clone());
            }
        }
        if let Ok(f) = std::env::var("FILTER") {
            if !stack.iter().any(|x| x.contains(&f)) {
                continue;
            }
        }
        all += w;
        if let Some(leaf) = stack.first() {
            *selfw.entry(leaf.clone()).or_default() += w;
            if let Some(l) = sampler::line_of(frames[0]) {
                *lines.entry(format!("{leaf} @ {l}")).or_default() += w;
            }
        }
        let mut seen = std::collections::HashSet::new();
        for f in &stack {
            if seen.insert(f.as_str()) {
                *total.entry(f.clone()).or_default() += w;
            }
        }
    }
    let top = |m: &BTreeMap<String, u64>, k: usize, title: &str| {
        println!("-- {title}");
        let mut v: Vec<_> = m.iter().collect();
        v.sort_by(|a, b| b.1.cmp(a.1));
        for (f, w) in v.into_iter().take(k) {
            println!("  {:6.2}%  {}", *w as f64 * 100.0 / all as f64, f.chars().take(150).collect::<String>());
        }
    };
    println!("{} samples", samples.head.len());
    top(&selfw, 40, "self");
    top(&total, 70, "inclusive");
    top(&lines, 90, "hottest leaf lines");
}

#[cfg(not(windows))]
fn real_main() {
    eprintln!("Windows only");
}

fn main() {
    std::thread::Builder::new().stack_size(512 << 20).spawn(real_main).unwrap().join().unwrap();
}
